pub mod app;
pub mod backends;
pub mod cache;
pub mod capture;
pub mod config;
pub mod context;
pub mod contract;
pub mod enhance;
pub mod gate;
pub mod history;
pub mod popup_layout;
pub mod redact;
pub mod render;
pub mod secrets;
pub mod session;

pub fn run() {
    app::run_tray();
}
