use anyhow::Ok;
use log::LevelFilter;
use simplelog::{
    ColorChoice::Auto, CombinedLogger, ConfigBuilder, TermLogger, TerminalMode::Mixed, WriteLogger,
};
use std::{fs::File, path::PathBuf};
use time::OffsetDateTime;

pub fn initialize_logging(output_path: &PathBuf) -> Result<(), anyhow::Error> {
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
    let t_logger = TermLogger::new(LevelFilter::Info, config.clone(), Mixed, Auto);
    let w_logger = WriteLogger::new(LevelFilter::Debug, config, file);
    CombinedLogger::init(vec![t_logger, w_logger])?;
    Ok(())
}
