use anyhow::anyhow;
use log::{debug, error, info, warn};
use notify::{
    Event, EventKind, RecursiveMode, Watcher,
    event::{AccessKind, AccessMode},
};
use shared::{clear_captured_logs, init_logging, take_captured_logs};
use std::fs::{read_dir, remove_dir_all, rename};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use crate::{limit::Limit, processing::process};

mod jellyfin;
mod limit;
mod probe;
mod processing;
mod sanitize;
mod transcode;
mod zip;

fn main() -> Result<(), anyhow::Error> {
    init_logging(None).expect("Error initializing logging");
    let encodes = Limit::new(1);

    cleanup_stale_artifacts();

    let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
    info!("Initializing Watcher");
    let mut watcher = notify::recommended_watcher(tx.clone())?;
    watcher.watch(
        Path::new("/home/jellyfin/landing/"),
        RecursiveMode::Recursive,
    )?;
    info!("Watching /home/jellyfin/landing/ for finished uploads");

    info!("Reading files to process");
    let new_files = read_dir(Path::new("/home/jellyfin/landing"))?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<PathBuf>, _>>()?
        .into_iter()
        .filter(|p| p.is_file() && p.extension() == Some("meta".as_ref()))
        .collect::<Vec<_>>();

    for file in new_files {
        let event =
            Event::new(EventKind::Access(AccessKind::Close(AccessMode::Write))).add_path(file);
        tx.send(Ok(event))?;
    }

    info!("Starting loop");

    loop {
        for res in &rx {
            match res {
                Ok(event) => {
                    if !matches!(
                        event.kind,
                        EventKind::Access(AccessKind::Close(AccessMode::Write,))
                    ) {
                        debug!("Ignoring non-close-write event: {:?}", event.kind);
                        continue;
                    }
                    for meta_path in event
                        .paths
                        .iter()
                        .filter(|p| p.extension() == Some("meta".as_ref()))
                    {
                        if !meta_path.exists() {
                            debug!(
                                "Ignoring duplicate event for already-processed {}",
                                meta_path.display()
                            );
                            continue;
                        }
                        clear_captured_logs();
                        let archive_path = meta_path.with_extension("");
                        info!("Detected finished upload: {}", meta_path.display());
                        if let Err(err) = process(meta_path.clone(), archive_path.clone(), &encodes)
                        {
                            error!(
                                "Error processing archive {}: {}",
                                archive_path.display(),
                                err
                            );
                            let logs = take_captured_logs();
                            if let Err(err) =
                                move_to_unresolved(archive_path, meta_path.clone(), logs)
                            {
                                error!("Error moving files to unresolved folder: {}", err)
                            }
                            continue;
                        }
                        info!("Archive {} processed successfully", meta_path.display());
                    }
                }
                Err(e) => return Err(anyhow!("Error watching files: {}", e)),
            }
        }
    }
}

// A run killed between finishing a delivery and cleaning up after itself
// (`processing.rs`'s final remove_file/remove_dir_all sweep) leaves behind a
// staging/delivery directory with no corresponding archive left in `landing`
// to ever retrigger its cleanup — otherwise-healthy interrupted runs still
// have their archive in `landing` and get reprocessed by the startup replay
// further down, which naturally overwrites whatever they left behind.
fn cleanup_stale_artifacts() {
    let root = Path::new("/home/jellyfin");
    let landing = root.join("landing");

    for kind in ["staging", "delivery"] {
        let dir = root.join(kind);
        let entries = match read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) => {
                debug!(
                    "Skipping stale-artifact sweep of {}: {}",
                    dir.display(),
                    err
                );
                continue;
            }
        };

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) => {
                    warn!("Failed to read entry in {}: {}", dir.display(), err);
                    continue;
                }
            };

            let path = entry.path();
            if !path.is_dir() {
                continue;
            }

            let Some(stem) = path.file_name().and_then(|s| s.to_str()) else {
                warn!(
                    "Skipping stale artifact with non-utf8 name: {}",
                    path.display()
                );
                continue;
            };

            let zip_path = landing.join(format!("{stem}.zip"));
            let meta_path = landing.join(format!("{stem}.zip.meta"));
            if zip_path.exists() && meta_path.exists() {
                debug!(
                    "Leaving {} in place — {} is still pending reprocessing",
                    path.display(),
                    meta_path.display()
                );
                continue;
            }

            info!(
                "Removing orphaned {} (no matching archive left in landing)",
                path.display()
            );
            if let Err(err) = remove_dir_all(&path) {
                warn!(
                    "Failed to remove stale artifact {}: {}",
                    path.display(),
                    err
                );
            }
        }
    }
}

fn move_to_unresolved(
    zip_file: PathBuf,
    meta_file: PathBuf,
    logs: Vec<String>,
) -> Result<(), anyhow::Error> {
    let target = PathBuf::from("/home/jellyfin/unresolved/");

    let zip_name = zip_file
        .file_name()
        .ok_or_else(|| anyhow!("Zip path {} has no file name", zip_file.display()))?;
    rename(&zip_file, target.join(zip_name))?;

    let meta_name = meta_file
        .file_name()
        .ok_or_else(|| anyhow!("Meta path {} has no file name", meta_file.display()))?;
    rename(&meta_file, target.join(meta_name))?;

    if !logs.is_empty() {
        let stem = zip_file
            .file_stem()
            .ok_or_else(|| anyhow!("Zip path {} has no file stem", zip_file.display()))?;
        let log_path = target.join(format!("{}.log", stem.to_string_lossy()));
        if let Err(err) = std::fs::write(&log_path, logs.join("\n")) {
            warn!("Failed to write run log to {}: {}", log_path.display(), err);
        }
    }

    Ok(())
}
