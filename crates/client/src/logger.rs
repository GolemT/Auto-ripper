use anyhow::Ok;
use log::LevelFilter;
use simplelog::{
    ColorChoice::Auto, CombinedLogger, ConfigBuilder, TermLogger, TerminalMode::Mixed, WriteLogger,
};
use std::{fs::File, path::PathBuf};
use time::OffsetDateTime;

pub fn initialize_logging(output_path: &PathBuf) -> Result<(), anyhow::Error> {
    let config = ConfigBuilder::new().add_filter_allow_str("client").build();
    let file = File::create(output_path.join(format!("{}.log", OffsetDateTime::now_utc())))
        .expect("File creation failed");
    let t_logger = TermLogger::new(LevelFilter::Info, config.clone(), Mixed, Auto);
    let w_logger = WriteLogger::new(LevelFilter::Debug, config, file);
    CombinedLogger::init(vec![t_logger, w_logger])?;
    Ok(())
}
