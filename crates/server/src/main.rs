use shared::init_logging;

fn main() -> Result<(), anyhow::Error> {
    init_logging(None)?;
    println!("Hello, world!");

    Ok(())
}
