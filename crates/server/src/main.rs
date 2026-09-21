use shared::init_logging;

fn main() -> Result<(), anyhow::Error> {
    init_logging(None).expect("Error initializing logging");
    println!("Hello, world!");

    Ok(())
}
