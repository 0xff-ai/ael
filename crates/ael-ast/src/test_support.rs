//! Domain-modeled test fixtures and typed accessors for language-pack and AST suites.
//!
//! Enabled via the opt-in `test-support` feature so production builds stay lean.

use std::collections::BTreeMap;
use std::fs;
use std::ops::{Deref, DerefMut};
use std::path::Path;

use crate::{
    DirSource, PinScheme, Registry, RegistryBuilder, ResolvedImportTarget, SourceSet as _,
    SymbolIndex, SymbolKind, SymbolSpan,
};

impl Registry {
    /// Build a registry holding only what `register`, a language crate's entry point, adds.
    #[must_use]
    pub fn from_pack(register: impl FnOnce(&mut RegistryBuilder)) -> Self {
        let mut builder = RegistryBuilder::new();
        register(&mut builder);
        builder.build()
    }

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
    /// in the test verification index (for barrels, facades, umbrella headers, and tests).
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
            index.insert_test(file, source);
        }
        index
    }

    /// Build a disk-backed [`TestIndex`] directly from an on-disk fixture directory with all
    /// registered languages enabled (zero temporary copy).
    #[must_use]
    pub fn fixture_index(&'static self, root: &Path) -> TestIndex {
        let config = self.all_registered_config(&[]);
        TestIndex(SymbolIndex::build_with_registry(root, &config, self))
    }

    /// Materialize `files` into `root` and build a disk-backed [`TestIndex`] with all registered
    /// languages enabled and `exclude` patterns omitted from indexing and manifest discovery.
    #[must_use]
    pub fn repo_index(
        &'static self,
        root: &Path,
        files: &[(&str, &str)],
        exclude: &[&str],
    ) -> TestIndex {
        write_files(root, files);
        let config = self.all_registered_config(exclude);
        TestIndex(SymbolIndex::build_with_registry(root, &config, self))
    }

    /// Assert that `source` yields exactly the `expected` `(tag, line)` labels in order, each in
    /// `file` and with a scope hash.
    #[track_caller]
    pub fn assert_labels(&self, file: &str, source: &str, expected: &[(&str, usize)]) {
        let labels = self.extract_labels(Path::new(file), source);
        let found: Vec<_> = labels
            .iter()
            .map(|label| (label.tag.as_str(), label.line))
            .collect();
        assert_eq!(found, expected);
        for label in &labels {
            assert_eq!(label.file.as_str(), file);
            assert_blake3_hex(label.scope_hash.as_deref());
        }
    }

    /// Assert that the first label's scope hash covers the tokens of its own callable and nothing
    /// else.
    ///
    /// `source(body, n)` renders the labelled callable around `body`, and a sibling that contains
    /// `n`. `reformatted` differs from `body` only in comments and whitespace; `guarded` adds a
    /// condition around it.
    #[track_caller]
    pub fn assert_label_hash_tracks_tokens(
        &self,
        file: &str,
        source: impl Fn(&str, u32) -> String,
        body: &str,
        reformatted: &str,
        guarded: &str,
    ) {
        let hash = |source: String| {
            self.extract_labels(Path::new(file), &source)
                .swap_remove(0)
                .scope_hash
        };
        let base = hash(source(body, 1));
        assert_blake3_hex(base.as_deref());
        assert_eq!(base, hash(source(reformatted, 2)), "comments or a sibling");
        assert_ne!(base, hash(source(guarded, 1)), "added condition");
    }

    /// Assert that the body hash of the function `compute` ignores comments and whitespace but
    /// covers its tokens.
    ///
    /// `source` must contain `x + 1` and `statement`; `reformatted` differs from `statement` only
    /// in comments and whitespace.
    #[track_caller]
    pub fn assert_body_hash_tracks_tokens(
        &self,
        file: &str,
        source: &str,
        statement: &str,
        reformatted: &str,
    ) {
        let hash = |source: &str| {
            self.extract_symbols(Path::new(file), source)
                .iter()
                .find(|span| span.name == "compute")
                .expect("function `compute`")
                .body_hash()
                .map(str::to_owned)
        };
        let edit = |from: &str, to: &str| {
            assert!(source.contains(from), "`{from}` is not in the source");
            hash(&source.replace(from, to))
        };
        let base = hash(source);
        assert_blake3_hex(base.as_deref());
        assert_eq!(base, edit(statement, reformatted), "comments");
        assert_ne!(base, edit("x + 1", "x + 2"), "changed token");
    }

    /// Assert that building `root` cold matches sequentially inserting every non-excluded file
    /// into [`SymbolIndex::for_checkout`] followed by [`SymbolIndex::refresh_probes`].
    #[track_caller]
    pub fn assert_cold_matches_incremental(&'static self, root: &Path) {
        let config = self.all_registered_config(&[]);
        let cold = SymbolIndex::build_with_registry(root, &config, self);
        let source = DirSource::with_schema(root, self.schema().clone());
        let mut live = SymbolIndex::for_checkout(root, &config, self);
        for entry in source.entries().expect("enumerate fixture dir") {
            let bytes = source.read(&entry).expect("read fixture file");
            let text = String::from_utf8(bytes).expect("fixture file must be UTF-8");
            live.insert(entry.path.as_str(), &text);
        }
        live.refresh_probes(&source);

        let live_files: Vec<_> = live.parsed_files().collect();
        let cold_files: Vec<_> = cold.parsed_files().collect();
        assert_eq!(
            live_files,
            cold_files,
            "parsed files mismatch for {}",
            root.display()
        );
        assert_eq!(
            live.spans(),
            cold.spans(),
            "spans mismatch for {}",
            root.display()
        );
        assert_eq!(
            live.labels(),
            cold.labels(),
            "labels mismatch for {}",
            root.display()
        );
        for file in cold_files {
            let live_outcomes: Vec<_> = live
                .file_imports(file)
                .map(|imp| live.resolve_import_outcome(imp))
                .collect();
            let cold_outcomes: Vec<_> = cold
                .file_imports(file)
                .map(|imp| cold.resolve_import_outcome(imp))
                .collect();
            assert_eq!(
                live_outcomes,
                cold_outcomes,
                "import resolution outcomes mismatch in {file} for {}",
                root.display()
            );
        }
        assert!(
            live.same_state(&cold),
            "incremental index state diverged from cold build for {}",
            root.display()
        );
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

/// Assert that `spans` contains every `expected` `(kind, qualified name, is_public)` and no span
/// whose short name is in `absent`. A visibility of `None` is not checked.
#[track_caller]
pub fn assert_decls(
    spans: &[SymbolSpan],
    expected: &[(SymbolKind, &str, Option<bool>)],
    absent: &[&str],
) {
    for &(kind, name, public) in expected {
        assert!(
            spans.iter().any(|s| s.kind() == kind
                && s.qualified == name
                && public.is_none_or(|p| s.is_public() == p)),
            "missing ({kind:?}, {name}, {public:?}) in {spans:?}"
        );
    }
    for name in absent {
        assert!(
            !spans.iter().any(|s| s.name == *name),
            "unexpected `{name}` in {spans:?}"
        );
    }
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
