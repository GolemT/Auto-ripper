use shared::init_logging;

mod jellyfin;
mod transcode;
mod zip;

fn main() -> Result<(), anyhow::Error> {
    init_logging(None).expect("Error initializing logging");

    Ok(())
}
