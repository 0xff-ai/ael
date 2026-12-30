//! Emits `AEL_KCL_COMPILER_HASH` from compiler, model and schema sources and pinned `kcl-*` lockfile entries
//! so the persistent compile cache automatically invalidates when compilation semantics change.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

fn hash_field(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn extract_kcl_lock_blocks(lock_text: &str) -> Vec<&str> {
    lock_text
        .split("[[package]]")
        .filter(|block| {
            block
                .lines()
                .find_map(|line| line.trim().strip_prefix("name = \""))
                .is_some_and(|rest| rest.starts_with("kcl-"))
        })
        .map(str::trim)
        .collect()
}

fn main() -> io::Result<()> {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&manifest_dir);

    let mut hasher = blake3::Hasher::new();
    hash_field(&mut hasher, b"ael-kcl-compiler-hash-v1");

    for rel_dir in ["crates/ael-kcl/src", "crates/ael-model/src", "schema"] {
        let dir = workspace_root.join(rel_dir);
        let mut files = Vec::new();
        if dir.exists() {
            for entry in WalkDir::new(&dir).sort_by_file_name() {
                let entry = entry?;
                if entry.file_type().is_dir() {
                    println!("cargo:rerun-if-changed={}", entry.path().display());
                } else if entry.file_type().is_file() {
                    files.push(entry.into_path());
                }
            }
        }
        hash_field(&mut hasher, rel_dir.as_bytes());
        hasher.update(&(files.len() as u64).to_le_bytes());
        for file in files {
            println!("cargo:rerun-if-changed={}", file.display());
            let rel = file.strip_prefix(workspace_root).unwrap_or(&file);
            let normalized = rel.to_string_lossy().replace('\\', "/");
            hash_field(&mut hasher, normalized.as_bytes());
            hash_field(&mut hasher, &fs::read(&file)?);
        }
    }

    let lock_path = workspace_root.join("Cargo.lock");
    if lock_path.is_file() {
        println!("cargo:rerun-if-changed={}", lock_path.display());
        let lock_text = fs::read_to_string(&lock_path)?;
        let blocks = extract_kcl_lock_blocks(&lock_text);
        hash_field(&mut hasher, b"kcl-lock-blocks");
        hasher.update(&(blocks.len() as u64).to_le_bytes());
        for block in blocks {
            hash_field(&mut hasher, block.as_bytes());
        }
    }

    println!(
        "cargo:rustc-env=AEL_KCL_COMPILER_HASH={}",
        hasher.finalize().to_hex()
    );
    Ok(())
}
