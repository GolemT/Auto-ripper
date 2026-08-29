
use anyhow::Ok;

mod installer;
mod mkv;
mod networking;

#[tokio::main]
async fn main() -> Result<(), anyhow::Error> {
    installer::setup()?;

    mkv::make_mkv()?;

    Ok(())
}

