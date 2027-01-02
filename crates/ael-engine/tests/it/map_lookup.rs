//! Keyword search over this repository's own spec, with developer tasks as queries.

use std::path::Path;

use ael_engine::MapLookup;
use ael_testkit::TestRepo;

use crate::open_engine;

/// Tasks from the comparison that chose the ranking. A model that had not seen the spec picked the
/// keywords, so some match nothing. Each task lists the entities that answer it.
const TASKS: &[(&str, &[&str])] = &[
    // "After I upgrade the binary, commands still seem to be answered by the old version."
    (
        "daemon version reuse socket spawn upgrade",
        &["operation.serve_uds_daemon"],
    ),
    // "Every retry in the same tab shows the same network error until I reload."
    (
        "github cache retry fetch snapshot static",
        &["state.bundle_cache", "operation.load_github_workspace"],
    ),
    // "Add support for Kotlin source files."
    (
        "kotlin language parser extract symbols imports",
        &[
            "decision.isolated_language_packs",
            "invariant.language_pack_isolation",
            "component.ael_langs",
        ],
    ),
    // "The pre-commit check complains about code I haven't staged yet."
    (
        "pre-commit staged index hook stash worktree",
        &["operation.enforce_agent_and_git_hooks"],
    ),
    // "Behind a reverse proxy, every request to the web UI comes back 403."
    (
        "host origin 403 proxy rebinding allowlist",
        &["operation.serve_workbench_http"],
    ),
    // "`ael history` only shows commits since the entity was renamed."
    (
        "rename history why predecessor removed commit",
        &["operation.explain_history"],
    ),
    // "Can saving a file while a compile runs store the wrong result under the old hash?"
    (
        "cache compile hash fingerprint stale snapshot",
        &["decision.compile_snapshot", "component.ael_kcl"],
    ),
];

#[test]
fn keywords_picked_blind_find_the_entities_that_answer_a_task() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.ael");
    let repo = TestRepo::non_git();
    repo.copy_spec_dir(spec);
    let mut engine = open_engine(&repo);
    let overview = engine.map().unwrap();
    assert_eq!(overview.system, "AEL");
    assert!(
        overview
            .context
            .system
            .as_ref()
            .is_some_and(|sys| !sys.statement.is_empty()),
        "expected .ael/context.k system statement in map overview"
    );
    for (keywords, answers) in TASKS {
        let MapLookup::Search(search) = engine.map_lookup(keywords).unwrap() else {
            panic!("`{keywords}` is no component ID");
        };
        let found: Vec<&str> = search.matches.iter().map(|m| m.entity.as_str()).collect();
        assert!(found.len() <= 10, "{keywords}: {found:?}");
        assert!(
            found.iter().take(5).any(|entity| answers.contains(entity)),
            "`{keywords}` should rank one of {answers:?} in the top five, got {found:?}"
        );
    }
}
