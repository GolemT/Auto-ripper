#![windows_subsystem = "windows"]

use log::{error, info};
use shared::init_logging;
use std::fs::create_dir;
use std::sync::{Arc, Mutex};

mod alert;
mod app;
mod config;
#[cfg(debug_assertions)]
mod demo;
mod form;
mod state;
mod worker;

use ripper_core::installer::setup;
use ripper_core::networking::{start_connection_tailscale, stop_tailscale_connection};
use ripper_core::progress::ProgressHandle;

use crate::app::App;
use crate::config::Config;
use crate::form::Form;
use crate::state::AppState;

fn main() -> eframe::Result<()> {
    let home_dir = std::env::home_dir().expect("Couldnt find Home directory");
    let output_path = home_dir.join("Videos").join("staging");
    if !output_path.exists() {
        create_dir(&output_path).expect("Failed to create staging directory");
    }
    init_logging(Some(&output_path)).expect("Logging initialisation errored");
    let app = App {
        form: Form::default(),
        config: Config::default(),
        output_path,
        status: Arc::new(Mutex::new(AppState::Idle)),
        progress: ProgressHandle::default(),
        worker: None,
    };
    let demo = demo_mode();
    if demo {
        info!("Demo mode: skipping setup and tailscale");
    } else {
        setup().expect("setup failed");
        start_connection_tailscale(&app.config.tailscale_auth_key)
            .expect("tailscale connection failed");
        info!("Setup and networking completed");
    }

    let run_result = eframe::run_native(
        "Movie Ripper",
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
