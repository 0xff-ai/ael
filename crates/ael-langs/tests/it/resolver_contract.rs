use crate::support;
use ael_ast::{
    resolve::{FileFlags, Tier},
    *,
};
use rstest::rstest;

#[rstest]
#[case("types.d.ts", FileFlags::DECLARATION)]
#[case("app.spec.ts", FileFlags::TEST)]
#[case("foo_test.go", FileFlags::TEST)]
fn intrinsic_flags(#[case] file: &str, #[case] expected: FileFlags) {
    let parsed = ael_langs::builtins()
        .lower(&RepoPath::new(file), b"")
        .unwrap();
    assert!(parsed.flags.contains(expected));
}
#[test]
fn lower_once_keeps_labels_and_declaration_identity_across_tiers() {
    let path = RepoPath::new("src/lib.rs");
    let source = b"// @ael-label example\npub fn run() {}";
    let lowered = ael_langs::builtins().lower(&path, source).unwrap();
    let span = lowered.spans.iter().find(|s| s.name == "run").unwrap();
    let decl = span.as_decl().unwrap();
    assert_eq!(decl.canonical, span.canonical_name());
    assert!(decl.verifier_eligible);
    assert!(decl.parts.is_empty());
    assert_eq!(lowered.labels.len(), 1);
    let mut index = ael_langs::builtins().new_index();
    index.insert_lowered(lowered.clone(), Tier::VerificationOnly);
    index.retier(&IgnoreFilter::new(["other/**".into()]));
    assert!(!index.contains_file(&path));
    assert!(index.labels().is_empty());
    assert_eq!(
        index.file_verification_spans(&path),
        std::slice::from_ref(span)
    );
    index.insert_lowered(lowered.clone(), Tier::Production);
    assert_eq!(index.labels(), lowered.labels.as_ref());
}

#[test]
fn node_workspace_tracks_production_paths_outside_its_slot() {
    fn targets(index: &SymbolIndex) -> Vec<String> {
        index.resolve_import_targets(index.file_imports("app.ts").next().unwrap())
    }

    let before = index_with![
        "app.ts" => "import 'feature';",
        "tsconfig.json" => r#"{"compilerOptions":{"baseUrl":".","paths":{"feature":["feature.py","fallback.ts"]}}}"#,
        "fallback.ts" => "",
    ];
    assert_eq!(targets(&before), ["fallback.ts"]);

    let mut after = before.clone();
    let feature = ael_langs::builtins()
        .lower(&RepoPath::new("feature.py"), b"")
        .unwrap();
    after.insert_lowered(feature.clone(), Tier::Production);
    assert_eq!(targets(&after), ["feature.py"]);
    assert_eq!(targets(&before), ["fallback.ts"]);
    let affected = after.routing_affected(&before, &["feature.py".into()]);
    assert!(affected.contains("app.ts"));

    after.insert_lowered(feature, Tier::VerificationOnly);
    assert_eq!(targets(&after), ["fallback.ts"]);
    after.insert("feature.py", "");
    assert_eq!(targets(&after), ["feature.py"]);
    after.remove_file("feature.py");
    assert_eq!(targets(&after), ["fallback.ts"]);

    after.remove_file("tsconfig.json");
    assert!(targets(&after).is_empty());
    assert_eq!(targets(&before), ["fallback.ts"]);
}

#[test]
fn package_rename_changes_go_selections_at_the_same_destination() {
    let before = index_with![
        "go.mod" => "module example.org/app",
        "main.go" => "package main\nimport \"example.org/app/lib\"\nvar x = old.X\n",
        "lib/lib.go" => "package old\nconst X = 1\n",
    ];
    let mut after = before.clone();
    after.replace_file("lib/lib.go", "package renamed\nconst X = 1\n");

    let import = before.file_imports("main.go").next().unwrap();
    let old = before.resolve_import(import);
    let new = after.resolve_import(import);
    assert_eq!(old.files, new.files);
    assert!(old.names["lib/lib.go"].contains("X"));
    assert!(new.names["lib/lib.go"].is_empty());
    let affected = after.routing_affected(&before, &["lib/lib.go".into()]);
    assert!(affected.contains("main.go"));
}

#[test]
fn cached_lowering_respects_checkout_selection() {
    let config = ael_langs::builtins().config_from_ignore_patterns(&[]);
    let mut index = SymbolIndex::for_checkout(std::path::Path::new("."), &config);
    let path = RepoPath::new("A.java");
    assert!(!index.is_enabled_source(&path));
    for tier in [Tier::Production, Tier::VerificationOnly] {
        index.insert_lowered(
            ael_langs::builtins().lower(&path, b"class A {}").unwrap(),
            tier,
        );
    }
    assert_eq!(index.tier(&path), None);
}

#[test]
fn activation_change_rechecks_all_unchanged_callers_in_both_directions() {
    let config = ael_langs::builtins().config_from_ignore_patterns(&[]);
    let limited = config.clone().with_languages(
        ael_langs::builtins()
            .select_languages([ael_langs::builtins().language_id("rust").unwrap()].into())
            .unwrap(),
    );
    let index = |config: &IndexConfig| {
        let mut index = SymbolIndex::for_checkout(std::path::Path::new("."), config);
        index.insert("lib.rs", "pub struct X;");
        index.insert("main.rs", "fn main() {}");
        index
    };
    let full = index(&config);
    let limited = index(&limited);
    for (before, after) in [(&full, &limited), (&limited, &full)] {
        assert_eq!(
            after.routing_affected(before, &["main.rs".into()]),
            ["lib.rs"].into()
        );
    }
}

#[test]
fn late_probes_do_not_invent_negative_evidence() {
    let repo = support::TestRepo::non_git();
    let source = DirSource::new(repo.root());
    let mut index = ael_langs::builtins().build_index(repo.root(), &[]);
    let prior = index.clone();
    assert_eq!(index.probe("marker"), ProbeStatus::Unavailable);
    repo.write("marker", "");
    assert!(index.refresh_probes(&source));
    assert_eq!(index.probe("marker"), ProbeStatus::Enumerated);
    assert_eq!(prior.probe("marker"), ProbeStatus::Unavailable);
    repo.remove("marker");
    assert!(index.refresh_probes(&source));
    assert_eq!(index.probe("marker"), ProbeStatus::Absent);
}

pub(super) const TOY: LanguageMeta = LanguageMeta {
    id: LanguageId::new("toy"),
    display_name: "Toy",
    code_fence_tag: "toy",
    extensions: &["toy"],
    exact_filenames: &["Toyfile"],
    dir_entry_suffixes: &[],
    accepts_dot_anchor_separator: false,
    accepts_source_roots: false,
    collapse_build_variants: false,
    label_comment_forms: &[],
    notes: &[],
    capabilities: LanguageCapabilities {
        symbol_level_imports: false,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: false,
    },
    conventions: CoreLanguageConventions::EMPTY,
    maturity: LanguageMaturity::Stable,
};

#[test]
fn relative_import_probes_only_record_unresolved_alternatives() {
    let repo = support::TestRepo::non_git();
    repo.write("app.ts", "import './found'; import './missing';");
    repo.write("found.ts", "export {};");
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    assert_eq!(index.probe("missing.tsx"), ProbeStatus::Absent);
    assert_eq!(index.probe("found.tsx"), ProbeStatus::Unavailable);
}
