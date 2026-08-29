
use anyhow::Ok;

mod installer;
mod mkv;
mod networking;

#[tokio::main]
async fn main() -> Result<(), anyhow::Error> {
    mkv::make_mkv()?;

    Ok(())
}

