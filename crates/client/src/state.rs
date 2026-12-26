use ripper_core::Stage;
use std::fmt::Display;

pub enum AppState {
    Idle,
    Running(Stage),
    Done,
    Error(String),
}

impl Display for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AppState::Idle => write!(f, "Idle"),
            AppState::Running(Stage::Rip) => write!(f, "Ripping DvD"),
            AppState::Running(Stage::Zip) => write!(f, "Zipping up files"),
            AppState::Running(Stage::Send) => write!(f, "Sending data to remote"),
            AppState::Done => write!(f, "Done archiving data"),
            AppState::Error(msg) => write!(f, "Error Occured: {msg}"),
        }
    }
}
