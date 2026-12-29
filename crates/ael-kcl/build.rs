//! Emits `AEL_KCL_COMPILER_HASH` from compiler/model sources and pinned `kcl-*` lockfile entries
//! so the persistent compile cache automatically invalidates when compilation semantics change.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

struct Fnv1a128(u128);

impl Fnv1a128 {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

    const fn new() -> Self {
        Self(Self::OFFSET)
    }

    fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u128::from(byte);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn update_field(&mut self, bytes: &[u8]) {
        self.update(&(bytes.len() as u64).to_le_bytes());
        self.update(bytes);
    }

    fn finish_hex(&self) -> String {
        format!("{:032x}", self.0)
    }
}

fn collect_files(root: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if !root.exists() {
        return Ok(());
    }
    println!("cargo:rerun-if-changed={}", root.display());
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let meta = entry.file_type()?;
        if meta.is_dir() {
            collect_files(&path, out)?;
        } else if meta.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn extract_kcl_lock_blocks(lock_text: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    for block in lock_text.split("[[package]]") {
        let is_kcl = block
            .lines()
            .find_map(|line| line.trim().strip_prefix("name = \""))
            .is_some_and(|rest| rest.starts_with("kcl-"));
        if is_kcl {
            blocks.push(block.trim());
        }
    }
    blocks
}

fn main() -> io::Result<()> {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&manifest_dir);

    let mut hasher = Fnv1a128::new();
    hasher.update_field(b"ael-kcl-compiler-hash-v1");

    for rel_dir in ["crates/ael-kcl/src", "crates/ael-model/src"] {
        let dir = workspace_root.join(rel_dir);
        let mut files = Vec::new();
        collect_files(&dir, &mut files)?;
        files.sort();
        hasher.update_field(rel_dir.as_bytes());
        hasher.update(&(files.len() as u64).to_le_bytes());
        for file in files {
            println!("cargo:rerun-if-changed={}", file.display());
            let rel = file.strip_prefix(workspace_root).unwrap_or(&file);
            let normalized = rel.to_string_lossy().replace('\\', "/");
            hasher.update_field(normalized.as_bytes());
            let bytes = fs::read(&file)?;
            hasher.update_field(&bytes);
        }
    }

    let lock_path = workspace_root.join("Cargo.lock");
    if lock_path.is_file() {
        println!("cargo:rerun-if-changed={}", lock_path.display());
        let lock_text = fs::read_to_string(&lock_path)?;
        let blocks = extract_kcl_lock_blocks(&lock_text);
        hasher.update_field(b"kcl-lock-blocks");
        hasher.update(&(blocks.len() as u64).to_le_bytes());
        for block in blocks {
            hasher.update_field(block.as_bytes());
        }
    }

    println!(
        "cargo:rustc-env=AEL_KCL_COMPILER_HASH={}",
        hasher.finish_hex()
    );
    Ok(())
}
