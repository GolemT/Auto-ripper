use std::path::{Path, PathBuf};
use std::process::Command;

pub fn make_mkv() {
    let drive = get_drive();
}

#[cfg(target_os = "linux")]
fn get_drive() -> PathBuf {
    PathBuf::new()
}

#[cfg(target_os = "windows")]
fn get_drive() -> PathBuf {
    PathBuf::new()
}
