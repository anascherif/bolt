pub mod cache;
pub mod contract;
pub mod redact;
pub mod render;

pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
