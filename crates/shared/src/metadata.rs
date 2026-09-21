use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Movie, Show};

#[derive(Serialize, Deserialize, Clone)]
#[serde(tag = "type")]
pub enum ArchiveMetadata {
    Movie(Movie),
    Show(Show),
}

pub fn create_meta_file(path: &Path, metadata: &ArchiveMetadata) -> Result<(), anyhow::Error> {
    let json = serde_json::to_string_pretty(metadata)?;
    std::fs::write(path, json)?;
    Ok(())
}

pub fn read_meta_file(path: &Path) -> Result<ArchiveMetadata, anyhow::Error> {
    let contents = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&contents)?)
}
