mod config;
mod paths;
mod store;

fn main() -> anyhow::Result<()> {
    let cfg = config::Config::load()?;
    println!("{cfg:?}");
    Ok(())
}
