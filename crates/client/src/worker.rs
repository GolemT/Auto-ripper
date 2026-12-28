#[cfg(debug_assertions)]
use crate::demo;
use crate::state::AppState;
use eframe::egui;
use log::{error, info};
use ripper_core::networking::send_data;
use ripper_core::{Job, progress::ProgressHandle};
use shared::ArchiveMetadata;
use shared::create_meta_file;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

pub fn spawn(
    job: Job,
    metadata: ArchiveMetadata,
    status: Arc<Mutex<AppState>>,
    progress: ProgressHandle,
    ctx: egui::Context,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        #[cfg(debug_assertions)]
        if demo::enabled() {
            return demo::run(status, progress, ctx);
        }

        // One job at a time on this thread: a single-threaded runtime is enough.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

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

        let meta_path = job.meta_path();
        info!("Writing metadata file");
        if let Err(e) = create_meta_file(&meta_path, &metadata) {
            *status.lock().unwrap() = AppState::Error(format!("Error writing metadata: {e}"));
            ctx.request_repaint();
            error!("{e}");
            return;
        }

        info!("Sending metadata file");
        let result = rt.block_on(send_data(
            &job.server,
            &meta_path,
            &job.remote_meta_path(),
            &progress,
        ));

        if let Err(e) = result {
            let msg = format!("Error sending metadata: {}", error_chain(&e));
            error!("{msg}");
            *status.lock().unwrap() = AppState::Error(msg);
            ctx.request_repaint();
            return;
        }
        info!("Ripping Prozess finished successfully, removing local files");
        // Best effort: everything is on the server now, so a failure to
        // delete only gets logged and the run still counts as done.
        job.cleanup();
        *status.lock().unwrap() = AppState::Done;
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

#[cfg(test)]
mod tests {
    use super::*;
    use ripper_core::{RipperError, Stage};

    #[test]
    fn error_chain_joins_all_causes() {
        let err = RipperError::Stage {
            stage: Stage::Send,
            source: Box::new(RipperError::Io(std::io::Error::other("connection reset"))),
        };
        assert_eq!(
            error_chain(&err),
            "Send stage failed: I/O error: connection reset"
        );
    }

    #[test]
    fn error_chain_without_source_is_just_the_message() {
        let err = RipperError::AuthFailed {
            user: "ripper".into(),
        };
        assert_eq!(error_chain(&err), "authentication failed for user ripper");
    }
}
