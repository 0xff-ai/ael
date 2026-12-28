//! `ael.Slice`: which members it takes, and which fields may refer to one.

use ael_kcl::load_workspace;
use ael_model::EntityKey;
use ael_testkit::TestRepo;

use crate::check;

#[test]
fn a_slice_groups_entities_of_any_other_kind() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Component("wal") {**_doc}
            ael.Extern("fs") {**_doc}
            ael.Requirement("durable") {**_doc}
            ael.Operation("append") {
                **_doc
                owner = ref.Component("wal")
                satisfies = [ref.Requirement("durable")]
            }
            _shared = [ref.Requirement("durable"), ref.Component("wal")]
            ael.Slice("logging") {
                **_doc
                members = [ref.Operation("append"), ref.Extern("fs")] + _shared
            }
        "#,
    );
    let graph = load_workspace(repo.root()).unwrap().graph;
    assert_eq!(graph.diagnostics, []);
    let slice: EntityKey = "slice.logging".parse().unwrap();
    let members: Vec<_> = graph.entities[&slice]
        .as_slice()
        .unwrap()
        .members
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        members,
        [
            "operation.append",
            "component.fs",
            "requirement.durable",
            "component.wal"
        ]
    );
}

#[test]
fn each_rejected_member_is_reported_at_its_own_line() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("wal") {**_doc}
            ael.Component("pager") {**_doc}
            ael.Slice("logging") {**_doc, members = [ref.Component("wal")]}
            ael.Slice("commit") {
                **_doc
                members = [
                    ref.Component("wal")
                    ref.Slice("logging")  # error: spec/schema a slice cannot contain a slice
                    ref.Component("pager")
                    ref.Component("wal")  # error: spec/schema lists the member `component.wal` more than once
                    ref.Flow("commit")  # error: spec/unresolved-ref flow.commit
                    ref.Component("wal")  # error: spec/schema lists the member `component.wal` more than once
                ]
            }
        "#,
    );
}

#[test]
fn no_other_built_in_field_accepts_a_slice() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("wal") {**_doc, preserves = [ref.Invariant("ordered")]}
            ael.Slice("logging") {**_doc, members = [ref.Component("wal")]}
            ael.Invariant("ordered") {
                **_doc
                scope = [
                    ref.Component("wal")
                    ref.Slice("logging")  # error: spec/schema `scope` does not accept a slice
                ]
            }
        "#,
    );
}

#[test]
fn a_slice_needs_a_member_and_takes_no_verifier() {
    check(
        r#"
            //- .ael/system.k
            ael.Slice("logging") {**_doc, members = []}  # error: spec/schema at least one member
        "#,
    );
    check(
        r#"
            //- .ael/system.k
            ael.Component("wal") {**_doc}
            ael.Slice("logging") {
                **_doc
                members = [ref.Component("wal")]
                binds = [impl.Bind {verifiers = [impl.Symbol("appends")]}]  # error: spec/invalid-bind verifiers
            }
        "#,
    );
}
