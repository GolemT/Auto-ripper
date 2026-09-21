use anyhow::anyhow;
use log::{debug, error, info};
use notify::{
    Event, EventKind, RecursiveMode, Watcher,
    event::{AccessKind, AccessMode},
};
use shared::init_logging;
use std::fs::{read_dir, rename};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use crate::processing::process;

mod jellyfin;
mod processing;
mod transcode;
mod zip;

fn main() -> Result<(), anyhow::Error> {
    init_logging(None).expect("Error initializing logging");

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
    let target = PathBuf::from("/home/jellyfin/unresolved/");

    let zip_name = zip_file
        .file_name()
        .ok_or_else(|| anyhow!("Zip path {} has no file name", zip_file.display()))?;
    rename(&zip_file, target.join(zip_name))?;

    let meta_name = meta_file
        .file_name()
        .ok_or_else(|| anyhow!("Meta path {} has no file name", meta_file.display()))?;
    rename(&meta_file, target.join(meta_name))?;

    Ok(())
}
