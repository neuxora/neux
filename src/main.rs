#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod platform;
pub mod render;
pub mod services;
#[cfg(windows)]
mod onboarding;
#[cfg(windows)]
mod settings_window;
#[cfg(windows)]
mod update_popup;

#[cfg(windows)]
fn main() {
    // One-shot CLI clients (`activity`, `notify`, `timer`, `page`, `settings`): parse before any GUI init.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(parsed) = services::activities::parse_cli_command(&args) {
        let code = match parsed.and_then(win_app::send_cli_command) {
            Ok(()) => 0,
            Err(e) => {
                use std::io::Write;
                let _ = writeln!(std::io::stderr(), "neux: {e}");
                services::log::error("cli", format!("neux: {e}"));
                1
            }
        };
        std::process::exit(code);
    }
    if let Err(e) = win_app::run() {
        services::log::error("main", format!("Neux error: {e}"));
    }
}

#[cfg(not(windows))]
fn main() {
    services::log::warn("main", "Neux native engine targets Windows.");
}

#[cfg(windows)]
mod win_app;
