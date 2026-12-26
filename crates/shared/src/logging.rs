use log::{Log, Metadata, Record};
use simplelog::{
    ColorChoice, Config, ConfigBuilder, LevelFilter, SharedLogger, TermLogger, TerminalMode,
};
use simplelog::{CombinedLogger, TerminalMode::Mixed, WriteLogger};
use std::sync::{Mutex, OnceLock};
use std::{fs::File, path::Path};
use time::OffsetDateTime;

// Terminal-only, no log file: under systemd, stdout/stderr are captured by
// journald (`StandardOutput=journal`), which already owns rotation/history —
// a hand-rolled WriteLogger file would just grow unbounded on a daemon that
// never restarts as often as the client's per-run process does.
//
// The CapturingLogger below runs alongside it purely so a *single failed
// run's* lines can be dumped next to the archive in `unresolved/` — journald
// has the full history, but there's no per-archive slice of it without
// knowing exact timestamps, which is more friction than re-capturing here.
pub fn initialize_logging() -> Result<(), anyhow::Error> {
    let level = std::env::var("AUTO_RIPPER_LOG_LEVEL")
        .ok()
        .and_then(|s| s.parse::<LevelFilter>().ok())
        .unwrap_or(LevelFilter::Info);

    let config = ConfigBuilder::new().add_filter_allow_str("server").build();
    let term_logger = TermLogger::new(level, config, TerminalMode::Mixed, ColorChoice::Auto);
    let capture_logger: Box<dyn SharedLogger> = Box::new(CapturingLogger { level });
    CombinedLogger::init(vec![term_logger, capture_logger])?;
    Ok(())
}

struct CapturingLogger {
    level: LevelFilter,
}

fn capture_buffer() -> &'static Mutex<Vec<String>> {
    static CAPTURE: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    CAPTURE.get_or_init(|| Mutex::new(Vec::new()))
}

impl Log for CapturingLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            let line = format!("[{}] {}", record.level(), record.args());
            capture_buffer().lock().unwrap().push(line);
        }
    }

    fn flush(&self) {}
}

impl SharedLogger for CapturingLogger {
    fn level(&self) -> LevelFilter {
        self.level
    }

    fn config(&self) -> Option<&Config> {
        None
    }

    fn as_log(self: Box<Self>) -> Box<dyn Log> {
        self
    }
}

/// Discards anything captured so far. Call before starting a unit of work
/// (e.g. processing one archive) whose logs should be dumpable on their own,
/// independent of whatever was logged before it.
pub fn clear_captured_logs() {
    capture_buffer().lock().unwrap().clear();
}

/// Returns everything captured since the last `clear_captured_logs()` call
/// (or program start), and clears the buffer.
pub fn take_captured_logs() -> Vec<String> {
    std::mem::take(&mut *capture_buffer().lock().unwrap())
}

pub fn initialize_file_logging(output_path: &Path) -> Result<(), anyhow::Error> {
    let config = ConfigBuilder::new()
        .add_filter_allow_str("client")
        .add_filter_allow_str("ripper-core")
        .build();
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
    let file = File::create(output_path.join(filename))?;
    let t_logger = TermLogger::new(LevelFilter::Info, config.clone(), Mixed, ColorChoice::Auto);
    let w_logger = WriteLogger::new(LevelFilter::Debug, config, file);
    CombinedLogger::init(vec![t_logger, w_logger])?;
    Ok(())
}
