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
    assert!(!index.contains_file(&path));
    assert!(index.labels().is_empty());
    assert_eq!(
        index.file_verification_spans(&path),
        std::slice::from_ref(span)
    );
    index.insert_lowered(lowered.clone(), Tier::Production);
    assert_eq!(index.labels(), lowered.labels.as_ref());

    let excluded = ael_langs::builtins()
        .config_from_ignore_patterns(&[])
        .with_exclude(IgnoreFilter::new(["src/**".into()]));
    let mut excluded_index =
        SymbolIndex::for_checkout(std::path::Path::new("."), &excluded, ael_langs::builtins());
    excluded_index.insert_lowered(lowered.clone(), Tier::Production);
    excluded_index.insert_lowered(lowered, Tier::VerificationOnly);
    assert_eq!(excluded_index.tier(&path), None);
    assert!(excluded_index.labels().is_empty());
}

#[test]
fn cached_lowering_respects_checkout_selection() {
    let config = ael_langs::builtins()
        .config_from_ignore_patterns(&[])
        .with_languages(
            ael_langs::builtins()
                .select_languages([ael_langs::builtins().language_id("rust").unwrap()].into())
                .unwrap(),
        );
    let mut index =
        SymbolIndex::for_checkout(std::path::Path::new("."), &config, ael_langs::builtins());
    let path = RepoPath::new("app.py");
    assert!(!index.is_enabled_source(&path));
    for tier in [Tier::Production, Tier::VerificationOnly] {
        index.insert_lowered(
            ael_langs::builtins()
                .lower(&path, b"def run(): pass\n")
                .unwrap(),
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
        let mut index =
            SymbolIndex::for_checkout(std::path::Path::new("."), config, ael_langs::builtins());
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
