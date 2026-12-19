pub mod backends;
pub mod cache;
pub mod config;
pub mod contract;
pub mod enhance;
pub mod redact;
pub mod render;
pub mod secrets;

pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
