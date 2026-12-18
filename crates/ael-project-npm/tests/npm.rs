use ael_ast::core::RegistryBuilder;
use ael_project_npm::NPM_MODEL_ID;

#[test]
fn shared_npm_model_registers_idempotently_and_matches_manifests() {
    let mut b = RegistryBuilder::new();
    ael_project_npm::register(&mut b);
    ael_project_npm::register(&mut b);
    let registry = b.build();

    assert!(registry.project_models().contains(NPM_MODEL_ID));
    for manifest in [
        "package.json",
        "packages/web/package.json",
        "pnpm-workspace.yaml",
        "tsconfig.json",
        "tsconfig.base.json",
        "jsconfig.json",
    ] {
        assert!(registry.matches_manifest(manifest), "{manifest}");
    }
    assert!(!registry.matches_manifest("Cargo.toml"));
}
