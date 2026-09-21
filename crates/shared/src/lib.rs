use serde::{Deserialize, Serialize};

mod metadata;

pub use metadata::{ArchiveMetadata, create_meta_file, read_meta_file};

#[derive(Default, PartialEq, Clone, Copy)]
pub enum ContentType {
    #[default]
    Movie,
    Show,
}

#[derive(Serialize, Deserialize)]
pub struct Movie {
    pub title: String,
    pub release_year: i32,
}

#[derive(Serialize, Deserialize)]
pub struct Show {
    pub title: String,
    pub release_year: i32,
    pub season: i32,
    pub disk: i32,
}
