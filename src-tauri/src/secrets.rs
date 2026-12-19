use keyring::v1::Entry;

const SERVICE: &str = "prompt-enhancer";

pub fn get_key(user: &str) -> Option<String> {
    Entry::new(SERVICE, user).ok()?.get_password().ok().filter(|k| !k.trim().is_empty())
}

pub fn set_key(user: &str, key: &str) -> Result<(), String> {
    let entry = Entry::new(SERVICE, user).map_err(|e| e.to_string())?;
    entry.set_password(key.trim()).map_err(|e| e.to_string())
}

fn groq_from_user_environment() -> Option<String> {
    std::env::var("GROQ_API_KEY").ok().filter(|k| !k.is_empty()).or_else(|| {
        windows_registry::CURRENT_USER
            .open("Environment")
            .ok()?
            .get_string("GROQ_API_KEY")
            .ok()
            .filter(|k| !k.is_empty())
    })
}

pub fn import_groq_from_env() -> bool {
    if get_key("groq").is_some() {
        return false;
    }
    match groq_from_user_environment() {
        Some(k) => set_key("groq", &k).is_ok(),
        None => false,
    }
}
