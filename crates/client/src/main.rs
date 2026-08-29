use anyhow::Ok;

mod installer;
mod mkv;

#[tokio::main]
async fn main() -> Result<(), anyhow::Error> {
    mkv::make_mkv()?;

    Ok(())
}
