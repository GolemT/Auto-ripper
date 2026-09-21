use anyhow::anyhow;
use log::{debug, error, info};
use notify::{
    Event, EventKind, RecursiveMode, Watcher,
    event::{AccessKind, AccessMode},
};
use shared::init_logging;
use std::fs::rename;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::mpsc;

use crate::processing::process;

mod jellyfin;
mod processing;
mod transcode;
mod zip;

fn main() -> Result<(), anyhow::Error> {
    init_logging(None).expect("Error initializing logging");

    let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher = notify::recommended_watcher(tx)?;
    watcher.watch(
        Path::new("/home/jellyfin/landing/"),
        RecursiveMode::Recursive,
    )?;
    info!("Watching /home/jellyfin/landing/ for finished uploads");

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
                        let archive_path = meta_path.with_extension("");
                        info!("Detected finished upload: {}", meta_path.display());
                        if let Err(err) = process(meta_path.clone(), archive_path.clone()) {
                            error!(
                                "Error processing archive {}: {}",
                                archive_path.display(),
                                err
                            );
                            if let Err(err) = move_to_unresolved(archive_path, meta_path.clone()) {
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

fn move_to_unresolved(zip_file: PathBuf, meta_file: PathBuf) -> Result<(), anyhow::Error> {
    let target = PathBuf::from_str("/home/jellyfin/unresolved/").expect("Cant create pathbuf");
    rename(&zip_file, &target.join(zip_file.file_name().unwrap()))?;
    rename(&meta_file, &target.join(meta_file.file_name().unwrap()))?;
    Ok(())
}
