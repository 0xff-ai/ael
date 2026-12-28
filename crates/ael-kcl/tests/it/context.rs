//! Behavioral integration tests for Context declarations (`ael.System` and `ael.Term`):
//! standalone greenfield workspaces, extension subclasses, malformed/duplicate diagnostics,
//! partial compilation, persistent compile cache round-trip, and schema docs.

use std::path::Path;

use ael_kcl::{load_ontology_reference, load_workspace};
use ael_model::{Rule, Severity};
use ael_testkit::TestRepo;

#[test]
fn standalone_system_only_and_terms_only_greenfield_workspaces_compile_cleanly() {
    let sys_repo = TestRepo::non_git();
    sys_repo.with_kcl_mod("gorilla_mux", &[]).write_fixture(
        r#"
            //- .ael/system.k
            import ael

            ael.System {
                title = "Gorilla Mux"
                statement = "HTTP request router and URL matcher for Go net/http services."
                description = """
                Matches incoming requests against ordered routes using path templates.
                """
            }
        "#,
    );

    let ws = load_workspace(sys_repo.root()).expect("system-only workspace compiles");
    assert!(!ws.graph.has_errors(), "{:?}", ws.graph.diagnostics);
    assert!(ws.graph.entities.is_empty() && ws.has_declarations() && ws.context.terms.is_empty());
    let sys = ws.context.system.as_ref().expect("System present");
    assert_eq!(sys.title, "Gorilla Mux");
    assert!(
        sys.description
            .as_deref()
            .unwrap()
            .contains("path templates")
    );
    let loc = sys.loc.as_ref().expect("System loc captured");
    assert_eq!(
        (loc.file.as_path(), loc.line),
        (Path::new(".ael/system.k"), 3)
    );

    let terms_repo = TestRepo::non_git();
    terms_repo.with_kcl_mod("vocab_only", &[]).write_fixture(
        r#"
            //- .ael/terms.k
            import ael

            ael.Term {
                title = "Customer"
                statement = "External billing account owner."
                avoid = ["client"]
            }

            ael.Term {
                title = "Client"
                statement = "Outbound HTTP transport handle."
                avoid = ["consumer", "caller"]
            }
        "#,
    );

    let ws = load_workspace(terms_repo.root()).expect("terms-only workspace compiles");
    assert!(
        !ws.graph.has_errors(),
        "cross-term avoid must be allowed: {:?}",
        ws.graph.diagnostics
    );
    assert!(ws.graph.entities.is_empty() && ws.has_declarations() && ws.context.system.is_none());
    let titles: Vec<&str> = ws.context.terms.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["Customer", "Client"]);
    assert_eq!(ws.context.terms[0].avoid, ["client"]);
    assert_eq!(
        ws.context.terms[0]
            .loc
            .as_ref()
            .map(|l| (l.file.as_path(), l.line)),
        Some((Path::new(".ael/terms.k"), 3))
    );
    assert_eq!(ws.context.terms[1].loc.as_ref().unwrap().line, 9);
}

#[test]
fn duplicate_system_and_duplicate_or_conflicting_terms_produce_deterministic_diagnostics() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("dups", &[]).write_fixture(
        r#"
            //- .ael/a_context.k
            import ael

            ael.System {
                title = "Primary System"
                statement = "First system declaration."
            }

            ael.Term {
                title = "Reverse routing"
                statement = "Build concrete URLs from named routes."
                avoid = ["link generation"]
            }

            //- .ael/sub/b_context.k
            import ael

            ael.System {
                title = "Second System"
                statement = "Conflicting system declaration in another directory."
            }

            ael.Term {
                title = "reverse   routing"
                statement = "Duplicate canonical term across directories."
            }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("workspace compiles with diagnostics");
    assert!(ws.graph.has_errors());
    assert_eq!(ws.context.system.as_ref().unwrap().title, "Primary System");
    assert_eq!(ws.context.terms.len(), 1);

    let errs: Vec<&ael_model::Diagnostic> = ws
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.rule == Rule::SpecSchema)
        .collect();
    for (needle, origin, line) in [
        ("duplicate ael.System", ".ael/a_context.k:3", 3),
        ("duplicate ael.Term", ".ael/a_context.k:8", 8),
    ] {
        assert!(
            errs.iter().any(|d| {
                d.message.contains(needle)
                    && d.message.contains(origin)
                    && d.loc.as_ref().is_some_and(|l| {
                        l.file == Path::new(".ael/sub/b_context.k") && l.line == line
                    })
            }),
            "expected {needle} at .ael/sub/b_context.k:{line}: {errs:?}"
        );
    }
}

#[test]
fn malformed_blank_context_fields_fail_schema_checks() {
    for (name, snippet) in [
        (
            "blank_system_title",
            r#"import ael
ael.System { title = "   ", statement = "Valid statement." }
"#,
        ),
        (
            "blank_term_avoid",
            r#"import ael
ael.Term { title = "Route", statement = "Valid.", avoid = ["  "] }
"#,
        ),
        (
            "term_rejects_description",
            r#"import ael
ael.Term { title = "Route", statement = "Valid.", description = "Not allowed on Term." }
"#,
        ),
        (
            "system_missing_title",
            r#"import ael
ael.System { statement = "Missing title." }
"#,
        ),
    ] {
        let repo = TestRepo::non_git();
        repo.with_kcl_mod(name, &[]).spec("context.k", snippet);
        let ws = load_workspace(repo.root()).expect("compile returns diagnostics");
        assert!(
            ws.graph
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error && d.rule == Rule::SpecSchema),
            "{name}: expected spec/schema error, got {:?}",
            ws.graph.diagnostics
        );
    }
}

#[test]
fn partial_compilation_preserves_context_from_healthy_directories() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("partial_ctx", &[]).write_fixture(
        r#"
            //- .ael/context.k
            ael.System {
                title = "Healthy Context"
                statement = "Survives broken sibling directories."
            }

            ael.Term {
                title = "Route"
                statement = "Request predicate paired with a handler."
            }

            //- .ael/broken/bad.k
            ael.Component("broken") {
                title = ""
                statement = "Broken entity in sibling dir."
            }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("partial compile succeeds");
    assert!(!ws.compile_errors().is_empty());
    assert_eq!(ws.context.system.as_ref().unwrap().title, "Healthy Context");
    assert_eq!(ws.context.terms.len(), 1);
    assert_eq!(ws.context.terms[0].title, "Route");
}

#[test]
fn context_survives_extension_subclasses_and_cache_round_trip() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("ext_ctx", &[]).write_fixture(
        r#"
            //- .ael/ext/glossary.k
            schema DomainTerm(ael.Term):
                owner?: str

            //- .ael/system.k
            import ael
            import ext

            ael.System {
                title = "Cached Service"
                statement = "Verifies persistent compile cache round-trip."
            }

            ext.DomainTerm {
                title = "Lease"
                statement = "Time-bounded ownership grant."
                avoid = ["lock"]
                owner = "consensus"
            }

            ael.Component("core") {
                title = "Core"
                statement = "Core runtime."
            }
        "#,
    );

    // Cold compile followed by a warm compile hitting the persistent cache (v7).
    let first = load_workspace(repo.root()).expect("cold compile");
    let second = load_workspace(repo.root()).expect("cached compile");
    assert!(!first.graph.has_errors(), "{:?}", first.graph.diagnostics);
    assert_eq!(first.context, second.context);
    assert_eq!(
        second.context.system.as_ref().unwrap().title,
        "Cached Service"
    );
    assert_eq!(second.context.terms.len(), 1);
    assert_eq!(second.context.terms[0].title, "Lease");
    assert_eq!(second.context.terms[0].avoid, ["lock"]);
    assert_eq!(
        second.context.terms[0]
            .loc
            .as_ref()
            .map(|l| (l.file.as_path(), l.line)),
        Some((Path::new(".ael/system.k"), 9))
    );
}

#[test]
fn ontology_reference_places_context_before_four_facets_and_filters_system_and_term() {
    let reference = load_ontology_reference();
    let modules: Vec<&str> = reference
        .modules
        .iter()
        .map(|m| m.module.as_str())
        .collect();
    let context_idx = modules
        .iter()
        .position(|m| *m == "ael.context")
        .expect("ael.context");
    let intent_idx = modules
        .iter()
        .position(|m| *m == "ael.intent")
        .expect("ael.intent");
    assert!(context_idx < intent_idx, "{modules:?}");

    for (query, expected) in [("System", "System"), ("ael.Term", "Term")] {
        let filtered = reference.filter(query).expect(query);
        assert_eq!(filtered.modules.len(), 1);
        assert_eq!(filtered.modules[0].module, "ael.context");
        assert_eq!(filtered.modules[0].schemas[0].name, expected);
    }

    let ctx_mod = reference.filter("context").expect("filter(context)");
    assert_eq!(ctx_mod.modules[0].schemas.len(), 2);
    let term_doc = ctx_mod.modules[0]
        .schemas
        .iter()
        .find(|s| s.name == "Term")
        .expect("Term schema");
    assert_eq!(
        term_doc.parent, None,
        "Term must be standalone, not Documented"
    );
}
