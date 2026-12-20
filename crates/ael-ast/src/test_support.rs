//! Domain-modeled test fixtures and typed accessors for language-pack and AST suites.
//!
//! Enabled via the opt-in `test-support` feature so production builds stay lean.

use std::collections::BTreeMap;
use std::fs;
use std::ops::{Deref, DerefMut};
use std::path::Path;

use crate::{PinScheme, Registry, ResolvedImportTarget, SymbolIndex, SymbolKind, SymbolSpan};

impl Registry {
    /// Build an in-memory [`TestIndex`] containing `files`.
    #[must_use]
    pub fn test_index(&'static self, files: &[(&str, &str)]) -> TestIndex {
        let mut index = self.new_index();
        for &(path, src) in files {
            index.insert(path, src);
        }
        TestIndex(index)
    }

    /// Build a [`TestIndex`] for one consumer plus production `files`, keeping `ignored` files
    /// in the verification-only tier (for barrels, facades, and umbrella headers).
    #[must_use]
    pub fn consumer_index(
        &'static self,
        consumer: (&str, &str),
        files: &[(&str, &str)],
        ignored: &[(&str, &str)],
    ) -> TestIndex {
        let mut all = Vec::with_capacity(files.len() + 1);
        all.push(consumer);
        all.extend_from_slice(files);
        let mut index = self.test_index(&all);
        for &(file, source) in ignored {
            index.insert_verification_only(file, source);
        }
        index
    }

    /// Materialize `files` into `root` and build a disk-backed [`TestIndex`].
    #[must_use]
    pub fn repo_index(
        &'static self,
        root: &Path,
        files: &[(&str, &str)],
        ignored: &[&str],
    ) -> TestIndex {
        write_files(root, files);
        let ignored: Vec<String> = ignored.iter().map(|path| (*path).to_string()).collect();
        TestIndex(self.build_index(root, &ignored))
    }
}

/// Write repository-relative `(path, content)` fixtures under `root`.
pub fn write_files(root: &Path, files: &[(&str, &str)]) {
    for &(rel, source) in files {
        let full = root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create fixture parent dir");
        }
        fs::write(&full, source).expect("write fixture file");
    }
}

/// Assert `hash` is present and formatted as a 64-character hexadecimal BLAKE3 digest.
pub fn assert_blake3_hex(hash: Option<&str>) {
    let h = hash.expect("expected BLAKE3 hash");
    assert!(
        h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()),
        "expected 64-char hex digest, got {h}"
    );
}

/// Find the first symbol with the given `kind` and short `name`.
#[track_caller]
#[must_use]
pub fn find_symbol<'a>(spans: &'a [SymbolSpan], kind: SymbolKind, name: &str) -> &'a SymbolSpan {
    spans
        .iter()
        .find(|s| s.kind() == kind && s.name == name)
        .unwrap_or_else(|| panic!("missing ({kind:?}, {name}) in {spans:?}"))
}

/// Contract-scheme signature hash hex digest for the first declaration named `name`.
#[track_caller]
#[must_use]
pub fn contract_hash(spans: &[SymbolSpan], name: &str) -> String {
    spans
        .iter()
        .find(|span| span.name == name && span.as_decl().is_some())
        .unwrap_or_else(|| panic!("missing declaration `{name}` in {spans:?}"))
        .signature_hash_for_scheme(PinScheme::Contract)
        .expect("declaration has contract hash")
}

/// Wrapper around [`SymbolIndex`] with typed import and external resolution helpers.
#[derive(Debug, Clone)]
pub struct TestIndex(pub SymbolIndex);

impl Deref for TestIndex {
    type Target = SymbolIndex;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for TestIndex {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl TestIndex {
    /// Unwrap the underlying [`SymbolIndex`].
    #[must_use]
    pub fn into_inner(self) -> SymbolIndex {
        self.0
    }

    /// Resolved target file paths for every import in `file`, in source order.
    #[must_use]
    pub fn imports(&self, file: &str) -> Vec<Vec<String>> {
        self.0
            .file_imports(file)
            .map(|imp| self.0.resolve_import_targets(imp))
            .collect()
    }

    /// Resolved [`ResolvedImportTarget`] entries (including first re-export hop) for every import
    /// in `file`.
    #[must_use]
    pub fn detailed_imports(&self, file: &str) -> Vec<Vec<ResolvedImportTarget>> {
        self.0
            .file_imports(file)
            .map(|imp| self.0.resolve_import(imp).files)
            .collect()
    }

    /// Per-import map of destination file to sorted imported symbol names (`None` for star/whole
    /// module imports).
    #[must_use]
    pub fn import_names(&self, file: &str) -> Vec<BTreeMap<String, Option<Vec<String>>>> {
        self.0
            .file_imports(file)
            .map(|imp| {
                let res = self.0.resolve_import(imp);
                res.files
                    .iter()
                    .map(|target| {
                        let names = res
                            .names
                            .get(&target.file)
                            .map(|set| set.iter().cloned().collect());
                        (target.file.clone(), names)
                    })
                    .collect()
            })
            .collect()
    }

    /// Assert `span` resolves solely to the external package `specifier` matching its qualified
    /// name.
    #[track_caller]
    pub fn assert_external(&self, span: &SymbolSpan, specifier: &str) -> &Self {
        let resolution = self.0.resolve_import(span);
        assert!(resolution.files.is_empty(), "{span:?}");
        assert_eq!(resolution.external.len(), 1, "{span:?}");
        let import = &resolution.external[0].import;
        assert_eq!(import.specifier(), specifier);
        assert!(import.matches_declared(&span.qualified));
        self
    }
}
