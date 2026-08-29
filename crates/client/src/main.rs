use anyhow::Ok;

mod installer;
mod mkv;

#[tokio::main]
async fn main() -> Result<(), anyhow::Error> {
    installer::setup()?;

    mkv::make_mkv()?;

    Ok(())
}
