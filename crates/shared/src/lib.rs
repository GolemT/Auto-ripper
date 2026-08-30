use std::path::PathBuf;

#[derive(Default, PartialEq, Clone, Copy)]
pub enum ContentType {
    #[default]
    Movie,
    Show,
}

pub struct Movie {
    title: String,
    release_year: i32,
    path: PathBuf,
}

pub struct Show {
    title: String,
    release_year: i32,
    season: i32,
    episode: i32,
    path: PathBuf,
}
