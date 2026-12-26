#[path = "../build_version.rs"]
mod build_version;

use std::path::PathBuf;

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let root = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| "Pass the project directory.".to_owned())?;
    let (manifest_path, use_exact_tag) = match args.next() {
        None => (root.join("Cargo.toml"), true),
        Some(flag) if flag == "--development" => {
            let path = args
                .next()
                .filter(|_| args.next().is_none())
                .map(PathBuf::from)
                .ok_or_else(|| "Pass the snapshot manifest after --development.".to_owned())?;
            (path, false)
        }
        Some(_) => return Err("The only supported option is --development.".to_owned()),
    };
    let manifest = std::fs::read_to_string(manifest_path).map_err(|error| error.to_string())?;
    let baseline = manifest
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("version = \"")?
                .split_once('"')
                .map(|(value, _)| value)
        })
        .ok_or_else(|| "Cargo.toml has no package version.".to_owned())?;

    println!("{}", build_version::resolve(&root, baseline, use_exact_tag)?);
    Ok(())
}
