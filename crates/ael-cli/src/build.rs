use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=src/build.rs");
    #[cfg(feature = "embed-ui")]
    let assets = embedded_assets()?;
    #[cfg(not(feature = "embed-ui"))]
    let assets = String::new();
    let table = format!("static EMBEDDED_ASSETS: &[(&str, &[u8])] = &[{assets}];");
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    fs::write(output.join("embedded_ui.rs"), table)?;
    Ok(())
}

#[cfg(feature = "embed-ui")]
/// Each file of `ui/dist` as a `(name, bytes)` table row, sorted by name for binary search.
fn embedded_assets() -> Result<String, Box<dyn std::error::Error>> {
    use std::fmt::Write as _;

    let dist = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets manifest dir"))
        .join("../../ui/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    // Pages builds include exported demo workspaces that must never ship in the CLI.
    if dist.join("demo-data").exists() {
        return Err("ui/dist contains a Pages snapshot. Run `mise run ui-build`.".into());
    }
    if !dist
        .join("index.html")
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0)
    {
        return Err(
            "embed-ui requires a nonempty ui/dist/index.html. Run `mise run ui-build`.".into(),
        );
    }

    let mut assets = std::collections::BTreeMap::new();
    for entry in walkdir::WalkDir::new(&dist) {
        let entry = entry?;
        if entry.file_type().is_file() {
            let path = entry.path();
            let name = path
                .strip_prefix(&dist)?
                .to_str()
                .ok_or("non-UTF-8 asset path")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            let source = path.to_str().ok_or("non-UTF-8 UI source path")?;
            assets.insert(name, source.to_owned());
        }
    }
    let mut table = String::new();
    for (name, source) in assets {
        writeln!(table, "({name:?}, include_bytes!({source:?})),")?;
    }
    Ok(table)
}
