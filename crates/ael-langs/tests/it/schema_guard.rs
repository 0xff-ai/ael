use std::fs;
use std::path::{Path, PathBuf};

struct CrateManifest {
    path: PathBuf,
    parsed: toml::Value,
}

impl CrateManifest {
    fn load(path: PathBuf) -> Self {
        let raw = fs::read_to_string(&path).expect("read Cargo.toml");
        let parsed = toml::from_str(&raw).expect("parse Cargo.toml");
        Self { path, parsed }
    }

    fn deps_in(&self, section: &str) -> Vec<&str> {
        self.parsed
            .get(section)
            .and_then(toml::Value::as_table)
            .map(|table| table.keys().map(String::as_str).collect())
            .unwrap_or_default()
    }

    fn all_deps(&self) -> impl Iterator<Item = &str> {
        self.deps_in("dependencies")
            .into_iter()
            .chain(self.deps_in("dev-dependencies"))
    }

    fn assert_no_dep_prefix(&self, prefix: &str) {
        let offenders: Vec<_> = self
            .all_deps()
            .filter(|dep| dep.starts_with(prefix))
            .collect();
        assert!(
            offenders.is_empty(),
            "{} must not depend on `{prefix}*` crates: {offenders:?}",
            self.path.display()
        );
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crate manifest lives in <workspace>/crates/<crate>")
        .to_path_buf()
}

fn has_manual_schema_impl(source: &str) -> bool {
    let tree =
        ael_ast::parse_tree(&tree_sitter_rust::LANGUAGE.into(), source).expect("Rust parser");
    let mut pending = vec![tree.root_node()];
    while let Some(node) = pending.pop() {
        if node.kind() == "impl_item"
            && let Some(trait_node) = node.child_by_field_name("trait")
        {
            let path = trait_node.child_by_field_name("type").unwrap_or(trait_node);
            let name = path.child_by_field_name("name").unwrap_or(path);
            if &source[name.byte_range()] == "JsonSchema" {
                return true;
            }
        }
        let mut cursor = node.walk();
        pending.extend(node.named_children(&mut cursor));
    }
    false
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read source directory") {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(std::ffi::OsStr::to_str) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn schema_guard_rejects_multiline_generic_impls() {
    for handwritten in [
        "impl<T>\n schemars::JsonSchema for Foo<T> {}",
        "impl JsonSchema /* trait */ for Foo {}",
    ] {
        assert!(has_manual_schema_impl(handwritten), "{handwritten}");
    }
    for derived in [
        "// impl JsonSchema for Foo {}\n#[derive(schemars::JsonSchema)]\nstruct Foo;",
        "/* impl schemars::JsonSchema for Foo {} */\n#[derive(schemars::JsonSchema)]\nstruct Foo;",
        "const SAMPLE: &str = r#\"impl JsonSchema for Foo {}\"#;\n#[derive(schemars::JsonSchema)]\nstruct Foo;",
    ] {
        assert!(!has_manual_schema_impl(derived), "{derived}");
    }
}

#[test]
fn workspace_sources_contain_no_hand_written_schema_impls() {
    let crates_dir = workspace_root().join("crates");
    let mut files = Vec::new();
    for entry in fs::read_dir(&crates_dir).expect("read crates directory") {
        let src_dir = entry.expect("crate entry").path().join("src");
        if src_dir.is_dir() {
            collect_rs_files(&src_dir, &mut files);
        }
    }
    let offenders: Vec<_> = files
        .into_iter()
        .filter(|path| has_manual_schema_impl(&fs::read_to_string(path).expect("utf-8 source")))
        .map(|path| {
            path.strip_prefix(&crates_dir)
                .unwrap()
                .display()
                .to_string()
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "hand-written JSON Schema impls are forbidden; derive schemars::JsonSchema instead: {offenders:?}"
    );
}

#[test]
fn engine_manifest_has_no_grammar_dependencies() {
    CrateManifest::load(workspace_root().join("crates/ael-engine/Cargo.toml"))
        .assert_no_dep_prefix("tree-sitter-");
}
