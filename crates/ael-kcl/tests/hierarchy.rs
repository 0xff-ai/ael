use ael_kcl::load_workspace;
use ael_model::{EntityKey, EntityKind, FileRef};
use ael_testkit::TestRepo;

fn workspace() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.spec(
        "kcl.mod",
        r#"[package]
name = "nested"
edition = "v0.13.3"
version = "0.1.0"
[dependencies]
ael = { path = ".gen/ael" }
"#,
    );
    repo
}

#[test]
fn nested_operation_combines_inline_and_separate_bindings() {
    let repo = workspace();
    repo.spec(
        "storage.k",
        r#"import ael.author
import ael.impl

author.ComponentTree("storage") {
    definition = {title = "Storage", statement = "Stores data."}
    operations = {
        flush = {
            title = "Flush"
            statement = "Writes data."
            bindings = [{code = [impl.file("src/write.rs")]}]
        }
    }
}
"#,
    );
    repo.spec(
        "tests.k",
        r#"import ael.ref
import ael.impl
_flush = ref.component("storage").operation("flush")
impl.Bind(_flush) {verified_by = [impl.file("tests/write.rs")]}
"#,
    );
    let ws = load_workspace(repo.root()).unwrap();
    let graph = ws.graph;
    assert!(!graph.has_errors(), "{:?}", graph.diagnostics);
    assert_eq!(graph.entities.len(), 2);
    let key = EntityKey::new(EntityKind::Operation, "storage::flush");
    let op = &graph.entities[&key];
    assert_eq!(op.loc.as_ref().unwrap().line, 7);
    assert!(!op.extra.contains_key("bindings"));
    assert_eq!(graph.file_refs(&key), vec![&FileRef::new("src/write.rs")]);
    assert!(graph.has_verifiers_for(&key));
}

#[test]
fn tree_rejects_an_explicit_owner_identity() {
    let repo = workspace();
    repo.spec(
        "bad.k",
        r#"import ael.author
author.ComponentTree("storage") {
    definition = {id = "elsewhere", title = "Storage", statement = "Stores data."}
}
"#,
    );
    let ws = load_workspace(repo.root()).unwrap();
    assert!(ws.graph.has_errors());
}

#[test]
fn inline_builder_cannot_redirect_a_binding() {
    let repo = workspace();
    repo.spec(
        "bad.k",
        r#"import ael.author
import ael.ref
import ael.impl

_redirect = lambda target, fields { impl.Bind(ref.component("other")) {**fields} }
author.ComponentTree("store") {
    definition = {
        title = "Storage"
        statement = "Stores data."
        bindings = [{build = _redirect, owns = [impl.glob("src/**")]}]
    }
}
author.ComponentTree("other") {
    definition = {title = "Other", statement = "Other data."}
}
"#,
    );
    let ws = load_workspace(repo.root()).unwrap();
    assert!(ws.graph.has_errors());
}

#[test]
fn inline_pack_label_uses_the_component_target() {
    let repo = TestRepo::non_git();
    ael_kcl::init_workspace_with_ignores(
        repo.root(),
        Some("storage"),
        &[ael_model::PackId::Security],
        &[],
    )
    .unwrap();
    repo.spec(
        "storage.k",
        r#"import ael.author
import packs.security as security
_policy = lambda target, fields { security.Label(target) {**fields} }
author.ComponentTree("store") {
    definition = {
        title = "Storage"
        statement = "Stores data."
        bindings = [{build = _policy, privilege = "privileged"}]
    }
}
"#,
    );
    let graph = load_workspace(repo.root()).unwrap().graph;
    assert!(!graph.has_errors(), "{:?}", graph.diagnostics);
    assert_eq!(
        graph.component_privilege(&EntityKey::new(EntityKind::Component, "store")),
        ael_model::Privilege::Privileged
    );
}
