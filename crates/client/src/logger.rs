use anyhow::Ok;
use log::LevelFilter;
use simplelog::{
    ColorChoice::Auto, CombinedLogger, ConfigBuilder, TermLogger, TerminalMode::Mixed, WriteLogger,
};
use std::fs::File;

pub fn initialize_logging() -> Result<(), anyhow::Error> {
    let config = ConfigBuilder::new().add_filter_allow_str("client").build();
    let t_logger = TermLogger::new(LevelFilter::Info, config.clone(), Mixed, Auto);
    let w_logger = WriteLogger::new(
        LevelFilter::Debug,
        config,
        File::create("latest_run.log").unwrap(),
    );
    CombinedLogger::init(vec![t_logger, w_logger])?;
    Ok(())
}
