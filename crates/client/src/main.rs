#![windows_subsystem = "windows"]

use directories::ProjectDirs;
use log::error;
use shared::init_logging;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use tokio::fs::create_dir_all;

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
    let data_dir = data_dir();
    let output_path = data_dir.join("staging");
    if !output_path.exists() {
        _ = create_dir_all(&output_path);
    }
    let logging_path = data_dir.join("logs");
    if !logging_path.exists() {
        _ = create_dir_all(&logging_path);
    }
    let _ = init_logging(Some(&logging_path)).map_err(|_| init_logging(None));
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

    if !demo && let Err(e) = stop_tailscale_connection() {
        error!("Failed to disconnect tailscale: {e}");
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

fn data_dir() -> PathBuf {
    match ProjectDirs::from("", "", "auto-ripper") {
        Some(dirs) => dirs.data_local_dir().to_path_buf(),
        None => std::env::temp_dir().join("auto-ripper"),
    }
}
