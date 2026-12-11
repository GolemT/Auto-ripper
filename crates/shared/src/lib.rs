use serde::{Deserialize, Serialize};
use std::path::PathBuf;

mod logging;
mod metadata;

pub use logging::{clear_captured_logs, take_captured_logs};
use logging::{initialize_file_logging, initialize_logging};
pub use metadata::{ArchiveMetadata, create_meta_file, read_meta_file};

#[derive(Default, PartialEq, Clone, Copy)]
pub enum ContentType {
    #[default]
    Movie,
    Show,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Movie {
    pub title: String,
    pub release_year: i32,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Show {
    pub title: String,
    pub release_year: i32,
    pub season: i32,
    pub disk: i32,
}

pub fn init_logging(path: Option<&PathBuf>) -> Result<(), anyhow::Error> {
    match path {
        Some(x) => initialize_file_logging(x)?,
        None => initialize_logging()?,
    }

    Ok(())
}
