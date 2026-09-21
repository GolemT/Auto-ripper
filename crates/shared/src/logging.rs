use simplelog::{ColorChoice, ConfigBuilder, LevelFilter, TermLogger, TerminalMode};
use simplelog::{CombinedLogger, TerminalMode::Mixed, WriteLogger};
use std::{fs::File, path::PathBuf};
use time::OffsetDateTime;

// Terminal-only, no log file: under systemd, stdout/stderr are captured by
// journald (`StandardOutput=journal`), which already owns rotation/history —
// a hand-rolled WriteLogger file would just grow unbounded on a daemon that
// never restarts as often as the client's per-run process does.
pub fn initialize_logging() -> Result<(), anyhow::Error> {
    let level = std::env::var("AUTO_RIPPER_LOG_LEVEL")
        .ok()
        .and_then(|s| s.parse::<LevelFilter>().ok())
        .unwrap_or(LevelFilter::Info);

    let config = ConfigBuilder::new().add_filter_allow_str("server").build();
    TermLogger::init(level, config, TerminalMode::Mixed, ColorChoice::Auto)?;
    Ok(())
}

pub fn initialize_file_logging(output_path: &PathBuf) -> Result<(), anyhow::Error> {
    let config = ConfigBuilder::new().add_filter_allow_str("client").build();
    let now = OffsetDateTime::now_utc();
    let filename = format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}.log",
        now.year(),
        now.month() as u8,
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    );
    let file = File::create(output_path.join(filename)).expect("File creation failed");
    let t_logger = TermLogger::new(LevelFilter::Info, config.clone(), Mixed, ColorChoice::Auto);
    let w_logger = WriteLogger::new(LevelFilter::Debug, config, file);
    CombinedLogger::init(vec![t_logger, w_logger])?;
    Ok(())
}
