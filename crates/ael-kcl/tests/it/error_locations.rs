//! Lines that errors about references and active changes point to.

use crate::check;

#[test]
fn an_unresolved_reference_is_reported_at_its_own_line() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("core") {
                **_doc
                uses = [
                    ref.Component("disk") # error: spec/unresolved-ref component.disk in `uses`
                    ref.Extern("kernel") # error: spec/unresolved-ref component.kernel in `uses`
                ]
                forbids = [
                    ref.Component(
                        "disk" # error: spec/unresolved-ref component.disk in `forbids`
                        per = ref.Decision("layers") # error: spec/unresolved-ref decision.layers
                    )
                ]
            }
            ael.Component("net") {
                **_doc
                uses = [ref.Component("disk")] # error: spec/unresolved-ref component.net references unresolved target component.disk
            }
            ael.Operation("run") {
                **_doc
                owner = ref.Component("nobody") # error: spec/unresolved-ref component.nobody in `owner`
            }
        "#,
    );
}

#[test]
fn an_unresolved_reference_in_a_binding_is_reported_at_its_own_line() {
    check(
        r#"
            //- .ael/kcl.mod
            [package]
            name = "fixture"

            [dependencies]
            ael = { path = ".gen/ael" }
            packs = { path = ".gen/packs" }

            [ael]
            packs = ["security"]

            //- .ael/system.k
            import ael
            import ael.ref
            import packs.security

            ael.Component("core") {title = "Core", statement = "Core."}
            ael.Operation("run") {
                title = "Run"
                statement = "Run."
                owner = ref.Component("core")
                binds = [
                    security.Bind {
                        sanitizes = [ref.Invariant("clean")] # error: spec/unresolved-ref invariant.clean in `sanitizes`
                    }
                ]
            }
        "#,
    );
}

/// The reference is wrong where it is written, and the message names the declaration that holds it.
#[test]
fn an_unresolved_reference_in_a_variable_is_reported_at_the_variable() {
    check(
        r#"
            //- .ael/system.k
            _disk = ref.Component("disk") # error: spec/unresolved-ref component.core references unresolved target component.disk
            ael.Component("core") {
                **_doc
                uses = [_disk]
            }
        "#,
    );
}

#[test]
fn a_reference_with_a_computed_id_is_reported_at_its_call() {
    check(
        r#"
            //- .ael/system.k
            _prefix = "di"
            ael.Component("core") {
                **_doc
                parent = ref.Component("core")
                uses = [
                    ref.Component(_prefix + "sk") # error: spec/unresolved-ref component.disk
                ]
            }
        "#,
    );
}

/// No call in the source belongs to the declaration, so the error stays at the declaration.
#[test]
fn a_reference_without_a_call_in_the_source_is_reported_at_the_declaration() {
    check(
        r#"
            //- .ael/system.k
            _component = lambda id: str {
                ref.Component(id)
            }
            ael.Component("core") { # error: spec/unresolved-ref component.disk
                **_doc
                uses = [_component("disk")]
            }
        "#,
    );
}

#[test]
fn errors_in_a_change_are_reported_at_their_own_lines() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("core") {**_doc}

            //- .ael/changes/retire.k
            change.Change("retire") {
                **_doc
                rationale = "R."
                motivated_by = [ref.Decision("missing")] # error: spec/unresolved-ref decision.missing in `motivated_by`
                deprecates = [
                    ref.Component("core")
                    ref.Decision("missing") # error: spec/unresolved-ref decision.missing in `deprecates`
                ]
                waivers = [
                    change.Waiver {
                        rule = "arch/forbidden-dep"
                        scope = [ref.Component("gone")] # error: spec/unresolved-ref component.gone
                        reason = "R."
                    }
                    change.Waiver { # error: spec/invalid-waiver unknown or overly broad rule `drift`
                        rule = "drift"
                        scope = [ref.Component("gone")] # error: spec/unresolved-ref component.gone
                        reason = "R."
                    }
                ]
            }
            change.Change("retire") { # error: spec/duplicate-id duplicate active Change id
                **_doc
                rationale = "R."
            }
        "#,
    );
}

/// Authored entries and evaluated waivers do not correspond, so the waiver has the line of its Change.
#[test]
fn a_waiver_from_a_comprehension_is_reported_at_its_change() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("core") {**_doc}

            //- .ael/changes/retire.k
            change.Change("retire") { # error: spec/invalid-waiver `drift`
                **_doc
                rationale = "R."
                waivers = [
                    change.Waiver {rule = r, scope = [ref.Component("core")], reason = "R."} for r in ["arch/forbidden-dep", "drift"]
                ]
            }
        "#,
    );
}
