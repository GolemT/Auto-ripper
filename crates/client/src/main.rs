#![windows_subsystem = "windows"]

use log::error;
use shared::init_logging;
use std::fs::create_dir;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

mod alert;
mod app;
mod config;
mod dashboard;
#[cfg(debug_assertions)]
mod demo;
mod form;
mod settings;
mod state;
mod worker;

use ripper_core::networking::stop_tailscale_connection;

use crate::app::{App, Screen};
use crate::config::Config;
use crate::settings::SettingsForm;

fn main() -> eframe::Result<()> {
    let home_dir = std::env::home_dir().expect("Couldnt find Home directory");
    let output_path = home_dir.join("Videos").join("staging");
    if !output_path.exists() {
        create_dir(&output_path).expect("Failed to create staging directory");
    }
    init_logging(Some(&output_path)).expect("Logging initialisation errored");
    let demo = demo_mode();

    let tailscale_up = Arc::new(AtomicBool::new(false));
    let screen = match Config::load() {
        Ok(Some(config)) => Screen::start_setup(config, demo, tailscale_up.clone()),
        Ok(None) => Screen::Settings(SettingsForm::default()),
        Err(e) => Screen::Settings(SettingsForm::default().with_error(format!("{e:#}"))),
    };
    let app = App {
        screen,
        demo,
        tailscale_up: tailscale_up.clone(),
        output_path,
    };

    let run_result = eframe::run_native(
        "Auto-Ripper",
        eframe::NativeOptions::default(),
        Box::new(|_cc| Ok(Box::new(app))),
    );

    if !demo {
        if let Err(e) = stop_tailscale_connection() {
            error!("Failed to disconnect tailscale: {e}");
        }
    }

    run_result
}

/// See `demo.rs`. Always false in release builds, so the flag can't do
/// anything in a shipped binary.
fn demo_mode() -> bool {
    #[cfg(debug_assertions)]
    return demo::enabled();
    #[cfg(not(debug_assertions))]
    return false;
}
