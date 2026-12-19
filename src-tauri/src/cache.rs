use crate::contract::{Answer, EnhanceResponse};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub const DEFAULT_CAPACITY: usize = 200;

pub fn cache_key(redacted_text: &str, answers: &[Answer], settings_fingerprint: &str, prompt_version: &str) -> String {
    let answers_json = serde_json::to_string(answers).unwrap_or_default();
    let joined = [redacted_text, &answers_json, settings_fingerprint, prompt_version].join("\u{1f}");
    hex::encode(Sha256::digest(joined.as_bytes()))
}

pub struct ResultCache {
    path: PathBuf,
    capacity: usize,
    entries: Vec<(String, EnhanceResponse)>,
}

impl ResultCache {
    pub fn load(path: PathBuf, capacity: usize) -> Self {
        let entries = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self { path, capacity, entries }
    }

    pub fn get(&mut self, key: &str) -> Option<EnhanceResponse> {
        let i = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(i);
        let value = entry.1.clone();
        self.entries.push(entry);
        Some(value)
    }

    pub fn put(&mut self, key: String, value: EnhanceResponse) {
        self.entries.retain(|(k, _)| *k != key);
        self.entries.push((key, value));
        if self.entries.len() > self.capacity {
            let excess = self.entries.len() - self.capacity;
            self.entries.drain(..excess);
        }
        let _ = self.save();
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string(&self.entries)?)?;
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{parse_response, fixtures::GOOD};

    fn sample() -> EnhanceResponse {
        parse_response(GOOD).unwrap()
    }

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pe-cache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("cache.json")
    }

    #[test]
    fn key_changes_with_each_part() {
        let a = cache_key("t", &[], "xml", "v1");
        assert_ne!(a, cache_key("t2", &[], "xml", "v1"));
        assert_ne!(a, cache_key("t", &[], "markdown", "v1"));
        assert_ne!(a, cache_key("t", &[], "xml", "v2"));
        assert_eq!(a, cache_key("t", &[], "xml", "v1"));
    }

    #[test]
    fn put_get_persists_across_load() {
        let path = temp_path("persist");
        let mut c = ResultCache::load(path.clone(), 200);
        c.put("k".into(), sample());
        drop(c);
        let mut c2 = ResultCache::load(path, 200);
        assert_eq!(c2.get("k"), Some(sample()));
    }

    #[test]
    fn evicts_least_recent() {
        let path = temp_path("evict");
        let mut c = ResultCache::load(path, 2);
        c.put("a".into(), sample());
        c.put("b".into(), sample());
        assert!(c.get("a").is_some());
        c.put("c".into(), sample());
        assert!(c.get("b").is_none());
        assert!(c.get("a").is_some());
        assert!(c.get("c").is_some());
    }

    #[test]
    fn corrupt_file_gives_empty_cache() {
        let path = temp_path("corrupt");
        std::fs::write(&path, "not json").unwrap();
        let mut c = ResultCache::load(path, 200);
        assert!(c.get("k").is_none());
        c.put("k".into(), sample());
        assert!(c.get("k").is_some());
    }
}
