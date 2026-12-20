use crate::render::OutputFormat;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackendKind {
    Groq,
    Opencode,
    Openrouter,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub hotkey: String,
    pub backend_order: Vec<BackendKind>,
    pub opencode_models: Vec<String>,
    pub openrouter_models: Vec<String>,
    pub output_format: OutputFormat,
    pub ask_questions: bool,
    pub max_questions: usize,
    pub working_rules: bool,
    pub use_context: bool,
    pub keep_history: bool,
    pub disabled_apps: Vec<String>,
    pub fallback_editor: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "Ctrl+Shift+Space".into(),
            backend_order: vec![BackendKind::Groq, BackendKind::Openrouter],
            opencode_models: vec!["big-pickle".into(), "deepseek-v4.1-flash-free".into()],
            openrouter_models: vec![],
            output_format: OutputFormat::Xml,
            ask_questions: true,
            max_questions: 4,
            working_rules: true,
            use_context: true,
            keep_history: true,
            disabled_apps: vec![],
            fallback_editor: "notepad.exe".into(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("OpenRouter model {0} is not free (must end in :free or be openrouter/free)")]
    PaidModel(String),
    #[error("at most 3 OpenRouter models")]
    TooManyModels,
    #[error("max_questions must be 1-4")]
    BadMaxQuestions,
    #[error("{0}")]
    Toml(String),
    #[error("{0}")]
    Io(String),
}

impl Config {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.openrouter_models.len() > 3 {
            return Err(ConfigError::TooManyModels);
        }
        if let Some(m) = self
            .openrouter_models
            .iter()
            .find(|m| !(m.ends_with(":free") || m.as_str() == "openrouter/free"))
        {
            return Err(ConfigError::PaidModel(m.clone()));
        }
        if !(1..=4).contains(&self.max_questions) {
            return Err(ConfigError::BadMaxQuestions);
        }
        Ok(())
    }

    pub fn load_or_create(path: &Path) -> Result<Config, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(s) => {
                let c: Config = toml::from_str(&s).map_err(|e| ConfigError::Toml(e.to_string()))?;
                c.validate()?;
                Ok(c)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let c = Config::default();
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| ConfigError::Io(e.to_string()))?;
                }
                let text = toml::to_string_pretty(&c).map_err(|e| ConfigError::Toml(e.to_string()))?;
                std::fs::write(path, text).map_err(|e| ConfigError::Io(e.to_string()))?;
                Ok(c)
            }
            Err(e) => Err(ConfigError::Io(e.to_string())),
        }
    }

    pub fn fingerprint(&self) -> String {
        format!(
            "{:?}|{}|{}|{}",
            self.output_format, self.ask_questions, self.max_questions, self.working_rules
        )
    }
}

pub fn config_dir() -> PathBuf {
    config_dir_from(std::env::var_os("PE_CONFIG_DIR"))
}

// The app was called Prompt Enhancer before it became Bolt; keep the user's config, cache and sandbox.
pub fn migrate_config_dir(old: &std::path::Path, new: &std::path::Path) {
    if old.is_dir() && !new.exists() {
        let _ = std::fs::rename(old, new);
    }
}

pub fn migrate_legacy_config_dir() {
    if std::env::var_os("PE_CONFIG_DIR").is_none()
        && let Some(base) = dirs::config_dir()
    {
        migrate_config_dir(&base.join("prompt-enhancer"), &base.join("bolt"));
    }
}

fn config_dir_from(override_dir: Option<std::ffi::OsString>) -> PathBuf {
    if let Some(dir) = override_dir.filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("bolt")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pe-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.toml")
    }

    #[test]
    fn override_dir_wins() {
        assert_eq!(config_dir_from(Some(r"C:\scratch\pe".into())), PathBuf::from(r"C:\scratch\pe"));
    }

    #[test]
    fn empty_override_is_ignored() {
        assert!(config_dir_from(Some("".into())).ends_with("bolt"));
    }

    #[test]
    fn old_config_dir_is_moved_to_the_new_name() {
        let root = std::env::temp_dir().join(format!("pe-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new) = (root.join("prompt-enhancer"), root.join("bolt"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("config.toml"), "hotkey = \"Ctrl+Shift+Space\"\n").unwrap();
        migrate_config_dir(&old, &new);
        assert!(new.join("config.toml").exists());
        assert!(!old.exists());
    }

    #[test]
    fn existing_new_config_dir_is_left_alone() {
        let root = std::env::temp_dir().join(format!("pe-migrate2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new) = (root.join("prompt-enhancer"), root.join("bolt"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("config.toml"), "new").unwrap();
        migrate_config_dir(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("config.toml")).unwrap(), "new");
        assert!(old.exists());
    }

    #[test]
    fn default_is_valid() {
        assert!(Config::default().validate().is_ok());
    }

    #[test]
    fn rejects_paid_openrouter_model() {
        let mut c = Config::default();
        c.openrouter_models = vec!["anthropic/claude-sonnet-5.5".into()];
        assert!(matches!(c.validate(), Err(ConfigError::PaidModel(_))));
    }

    #[test]
    fn accepts_free_and_router() {
        let mut c = Config::default();
        c.openrouter_models = vec!["x/y:free".into(), "openrouter/free".into()];
        assert!(c.validate().is_ok());
    }

    #[test]
    fn rejects_four_openrouter_models() {
        let mut c = Config::default();
        c.openrouter_models = vec!["a:free".into(), "b:free".into(), "c:free".into(), "d:free".into()];
        assert!(matches!(c.validate(), Err(ConfigError::TooManyModels)));
    }

    #[test]
    fn rejects_max_questions_out_of_range() {
        let mut c = Config::default();
        c.max_questions = 0;
        assert!(c.validate().is_err());
        c.max_questions = 5;
        assert!(c.validate().is_err());
    }

    #[test]
    fn load_or_create_writes_defaults_then_reads_edits() {
        let path = temp_path("create");
        let first = Config::load_or_create(&path).unwrap();
        assert_eq!(first, Config::default());
        let edited = std::fs::read_to_string(&path).unwrap().replace("Ctrl+Shift+Space", "Ctrl+Alt+P");
        std::fs::write(&path, edited).unwrap();
        assert_eq!(Config::load_or_create(&path).unwrap().hotkey, "Ctrl+Alt+P");
    }

    #[test]
    fn partial_file_fills_defaults() {
        let path = temp_path("partial");
        std::fs::write(&path, "hotkey = \"Ctrl+Alt+P\"\n").unwrap();
        let c = Config::load_or_create(&path).unwrap();
        assert_eq!(c.hotkey, "Ctrl+Alt+P");
        assert_eq!(c.max_questions, 4);
        assert_eq!(c.backend_order, vec![BackendKind::Groq, BackendKind::Openrouter]);
    }

    #[test]
    fn context_settings_default_on() {
        let c = Config::default();
        assert!(c.use_context);
        assert!(c.keep_history);
    }

    #[test]
    fn old_config_without_context_keys_loads() {
        let path = temp_path("old-context");
        std::fs::write(&path, "hotkey = \"Ctrl+Alt+P\"\nworking_rules = false\n").unwrap();
        let c = Config::load_or_create(&path).unwrap();
        assert!(c.use_context && c.keep_history);
    }
}
