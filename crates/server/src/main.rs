use anyhow::anyhow;
use log::error;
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
    loop {
        for res in &rx {
            match res {
                Ok(event) => {
                    if !matches!(
                        event.kind,
                        EventKind::Access(AccessKind::Close(AccessMode::Write,))
                    ) {
                        continue;
                    }
                    for meta_path in event
                        .paths
                        .iter()
                        .filter(|p| p.extension() == Some("meta".as_ref()))
                    {
                        let archive_path = meta_path.with_extension("");
                        if let Err(err) = process(meta_path.clone(), archive_path.clone()) {
                            error!("Error Processing Archive: {}", err);
                            if let Err(err) = move_to_unresolved(archive_path, meta_path.clone()) {
                                error!("Error moving files to unresolved folder: {}", err)
                            }
                            continue;
                        }
                    }
                }
                Err(e) => return Err(anyhow!("Error watching files: {}", e)),
            }
        }
    }
}

fn move_to_unresolved(zip_file: PathBuf, meta_file: PathBuf) -> Result<(), anyhow::Error> {
    let target = PathBuf::from_str("/home/jellyfin/unresolved/").expect("Cant create pathbuf");
    rename(zip_file, &target)?;
    rename(meta_file, &target)?;
    Ok(())
}
