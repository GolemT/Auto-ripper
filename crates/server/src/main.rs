use anyhow::anyhow;
use shared::init_logging;
use std::fs::rename;
use std::path::PathBuf;
use std::str::FromStr;

use crate::processing::process;

mod jellyfin;
mod processing;
mod transcode;
mod zip;

fn main() -> Result<(), anyhow::Error> {
    init_logging(None).expect("Error initializing logging");

    loop {
        let meta_path = PathBuf::new();
        let archive_path = meta_path.with_extension("");
        process(meta_path.clone(), archive_path.clone()).map_err(|err| {
            move_to_unresolved(archive_path, meta_path).unwrap();
            return anyhow!("Error Processing archive: {}", err);
        })?
    }
}

fn move_to_unresolved(zip_file: PathBuf, meta_file: PathBuf) -> Result<(), anyhow::Error> {
    let target = PathBuf::from_str("/home/jellyfin/unresolved/").expect("Cant create pathbuf");
    rename(zip_file, &target)?;
    rename(meta_file, &target)?;
    Ok(())
}
