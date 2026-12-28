use anyhow::{Context, Result};
fn main() -> Result<()> {
    let arg = std::env::args_os()
        .nth(1)
        .context("Usage: lcta-engine JOB.json | --version")?;
    if arg == "--version" {
        println!("lcta-engine {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    neo_engine::batch::run(std::path::Path::new(&arg))
}
