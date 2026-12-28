#![windows_subsystem = "windows"]

use directories::ProjectDirs;
use log::error;
use shared::init_logging;
use std::fs::create_dir_all;
use std::path::{Path, PathBuf};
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
mod theme;
mod update;
mod worker;

use ripper_core::networking::stop_tailscale_connection;

use crate::app::{App, Screen};
use crate::config::Config;
use crate::settings::SettingsForm;
use crate::update::UpdateState;

fn main() -> eframe::Result<()> {
    let data_dir = data_dir();
    let output_path = data_dir.join("staging");
    ensure_dir(&output_path);
    let logging_path = data_dir.join("logs");
    ensure_dir(&logging_path);
    let _ = init_logging(Some(&logging_path)).map_err(|_| init_logging(None));
    let demo = demo_mode();

    let tailscale_up = Arc::new(AtomicBool::new(false));
    let screen = match Config::load() {
        // Configs from before the fingerprint existed: ask for it up front
        // rather than letting the first rip fail at the upload.
        Ok(Some(config)) => match config.host_key() {
            Ok(_) => Screen::start_setup(config, demo, tailscale_up.clone()),
            Err(e) => {
                Screen::settings(SettingsForm::from_config(&config).with_error(format!("{e:#}")))
            }
        },
        Ok(None) => Screen::settings(SettingsForm::default()),
        Err(e) => Screen::settings(SettingsForm::default().with_error(format!("{e:#}"))),
    };
    let app = App {
        screen,
        demo,
        tailscale_up: tailscale_up.clone(),
        output_path,
        update: UpdateState::start_check(),
    };

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Auto-Ripper")
            // Lets window managers match the window, e.g. Hyprland window rules.
            .with_app_id("auto-ripper")
            .with_icon(window_icon())
            // Tall enough for the tallest screen (settings with an error
            // on top) without scrolling; measured, so recheck after layout changes.
            .with_inner_size([600.0, 840.0])
            .with_min_inner_size([460.0, 520.0]),
        ..Default::default()
    };
    let run_result = eframe::run_native(
        "Auto-Ripper",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    );

    if !demo && let Err(e) = stop_tailscale_connection() {
        error!("Failed to disconnect tailscale: {e}");
    }

    run_result
}

/// Title bar / taskbar icon; see assets/icon. Wayland ignores it and goes
/// by the app id's desktop entry instead.
fn window_icon() -> eframe::egui::IconData {
    // Compiled in and checked by `window_icon_decodes`, so it can't fail.
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon/icon-128.png"))
        .expect("bundled icon is a valid PNG")
}

/// See `demo.rs`. Always false in release builds, so the flag can't do
/// anything in a shipped binary.
fn demo_mode() -> bool {
    #[cfg(debug_assertions)]
    return demo::enabled();
    #[cfg(not(debug_assertions))]
    return false;
}

/// Creates `path` and any missing parents. Without the staging and log
/// directories nothing can work, so failing here is a hard stop.
fn ensure_dir(path: &Path) {
    if let Err(e) = create_dir_all(path) {
        panic!("Failed to create directory {}: {e}", path.display());
    }
}

fn data_dir() -> PathBuf {
    match ProjectDirs::from("", "", "auto-ripper") {
        Some(dirs) => dirs.data_local_dir().to_path_buf(),
        None => std::env::temp_dir().join("auto-ripper"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_icon_decodes() {
        let icon = super::window_icon();
        assert_eq!((icon.width, icon.height), (128, 128));
    }
}
