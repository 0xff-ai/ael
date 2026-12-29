use ael_engine::{Engine, EngineConfig};
use ael_testkit::TestRepo;
use ael_wasm::{GitMetadata, build_workbench_bundle};

#[test]
fn native_and_wasi_contracts_and_maps_expose_type_only_boundary_options() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"
import ael
import ael.impl
import ael.ref
ael.Component("parent") {
    title = "Parent", statement = "Parent."
    forbids = [ref.component("target", reason = "Rank", allow_explicit_type_only_imports = True)]
}
ael.Component("child") {title = "Child", statement = "Child.", parent = ref.component("parent")}
ael.Component("target") {title = "Target", statement = "Target."}
impl.Bind(ref.component("child")) {code = [impl.glob("app/**"), impl.file("app/main.ts")]}
impl.Bind(ref.component("target")) {code = [impl.glob("private/**")]}
"#,
        )
        .write("app/main.ts", "export const value = 1;")
        .write("private/main.ts", "export const target = 1;");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let native_map = serde_json::to_value(engine.map().unwrap()).unwrap();
    let native_contract =
        serde_json::to_value(engine.edit_contracts(&["app/main.ts".into()]).unwrap()).unwrap();
    let bundle = build_workbench_bundle(repo.root(), GitMetadata::default()).unwrap();
    let wasm_map = serde_json::to_value(&bundle.map).unwrap();
    assert_eq!(native_map["components"], wasm_map["components"]);
    let parent = native_map["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|component| component["id"] == "parent")
        .unwrap();
    assert_eq!(
        parent["forbids_allowing_explicit_type_only_imports"],
        serde_json::json!(["target"])
    );
    let native = &native_contract["items"][0]["contract"]["forbids"][0];
    let index = bundle.index.files["app/main.ts"].index;
    let wasm = serde_json::to_value(&bundle.files[index].contract).unwrap();
    assert_eq!(native, &wasm["items"][0]["contract"]["forbids"][0]);
    assert_eq!(native["allow_explicit_type_only_imports"], true);
    assert_eq!(native["declared_by"], "component.parent");
    let child = bundle.entities.iter().find(|snapshot| {
        snapshot
            .context
            .envelope
            .roots
            .iter()
            .any(|key| key.id.as_str() == "child")
    });
    assert!(child.is_some());
    let child = child.unwrap();
    let context = serde_json::to_value(&child.context).unwrap();
    assert!(
        context
            .to_string()
            .contains("allow_explicit_type_only_imports")
    );
    assert!(
        context
            .to_string()
            .contains("allows explicit type-only imports/exports")
    );
}
