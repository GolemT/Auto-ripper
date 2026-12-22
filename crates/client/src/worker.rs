#[cfg(debug_assertions)]
use crate::demo;
use crate::state::AppState;
use eframe::egui;
use log::{error, info};
use ripper_core::networking::send_data;
use ripper_core::{Job, progress::ProgressHandle};
use shared::ArchiveMetadata;
use shared::create_meta_file;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

pub fn spawn(
    job: Job,
    metadata: ArchiveMetadata,
    meta_path: PathBuf,
    meta_remote: String,
    status: Arc<Mutex<AppState>>,
    progress: ProgressHandle,
    ctx: egui::Context,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        #[cfg(debug_assertions)]
        if demo::enabled() {
            return demo::run(status, progress, ctx);
        }

        let rt = tokio::runtime::Runtime::new().unwrap();

        info!("Starting Ripping");
        let result = rt.block_on(job.run(&progress, |stage| {
            *status.lock().unwrap() = AppState::Running(stage);
            ctx.request_repaint();
        }));
        if let Err(e) = result {
            let msg = error_chain(&e);
            error!("{msg}");
            *status.lock().unwrap() = AppState::Error(msg);
            ctx.request_repaint();
            return;
        }

        info!("Writing metadata file");
        if let Err(e) = create_meta_file(&meta_path, &metadata) {
            *status.lock().unwrap() = AppState::Error(format!("Error writing metadata: {e}"));
            error!("{e}");
            return;
        }

        info!("Sending metadata file");
        let result = rt.block_on(send_data(&job.server, &meta_path, &meta_remote, &progress));

        if let Err(e) = result {
            let msg = format!("Error sending metadata: {}", error_chain(&e));
            error!("{msg}");
            *status.lock().unwrap() = AppState::Error(msg);
            ctx.request_repaint();
            return;
        }
        *status.lock().unwrap() = AppState::Done;
        info!("Ripping Prozess finished successfully!");
        ctx.request_repaint();
    })
}

/// `RipperError`'s Display only shows the outermost message ("Send stage
/// failed"); the actual cause sits in its `source()` chain.
fn error_chain(e: &dyn std::error::Error) -> String {
    let mut msg = e.to_string();
    let mut source = e.source();
    while let Some(cause) = source {
        msg.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    msg
}
