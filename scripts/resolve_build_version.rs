#[path = "../build_version.rs"]
mod build_version;

use std::path::PathBuf;

fn main() -> Result<(), String> {
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| "Pass the project directory.".to_owned())?;
    let manifest =
        std::fs::read_to_string(root.join("Cargo.toml")).map_err(|error| error.to_string())?;
    let baseline = manifest
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("version = \"")?
                .split_once('"')
                .map(|(value, _)| value)
        })
        .ok_or_else(|| "Cargo.toml has no package version.".to_owned())?;
    println!("{}", build_version::resolve(&root, baseline)?);
    Ok(())
}
