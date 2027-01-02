//! Static migration hints appended to KCL errors for names removed from the AEL ontology.
//!
//! When a removed field or module attribute matches, KCL's fuzzy `, did you mean '...'?` guess
//! is stripped and replaced with an exact pointer to the current syntax. Real typos that do not
//! match any removed name keep KCL's original message untouched.

/// Append a migration hint when `message` reports a removed AEL schema member or module
/// attribute. Returns `message` unchanged otherwise.
pub(crate) fn apply(message: &str) -> String {
    let base = strip_fuzzy_suggestion(message);
    if let Some((schema, member)) = parse_member_error(base)
        && let Some(hint) = member_hint(schema, member)
    {
        return format!("{base}; {hint}");
    }
    if let Some((container, attr)) = parse_attr_error(base)
        && let Some(hint) = attr_hint(container, attr)
    {
        return format!("{base}; {hint}");
    }
    message.to_owned()
}

fn strip_fuzzy_suggestion(text: &str) -> &str {
    match text.find(", did you mean '") {
        Some(idx) if text[idx..].ends_with("'?") => &text[..idx],
        _ => text,
    }
}

fn parse_member_error(base: &str) -> Option<(&str, &str)> {
    let rest = base.strip_prefix("Cannot add member '")?;
    let (member, rest) = rest.split_once("' to ")?;
    let rest = rest.strip_prefix("schema ").unwrap_or(rest);
    let schema = rest.strip_prefix('\'')?.strip_suffix('\'')?;
    Some((schema, member))
}

fn parse_attr_error(base: &str) -> Option<(&str, &str)> {
    let rest = base.strip_prefix("attribute '")?;
    let (attr, rest) = rest.split_once("' not found in '")?;
    let container = rest.strip_suffix('\'')?;
    Some((container, attr))
}

fn member_hint(schema: &str, member: &str) -> Option<&'static str> {
    if member == "verified_by" {
        return Some("use `binds = [impl.Bind { verifiers = [...] }]` instead");
    }
    match (schema, member) {
        ("Bind", "target") => {
            Some("move this `Bind` into the entity's `binds = [...]` list and remove `target`")
        }
        ("Bind", "unverified") => Some("use `gaps = [impl.Gap { reason = \"...\" }]` instead"),
        ("Bind", "packages") => Some("use `code = [impl.Package(\"...\")]` instead"),
        ("Bind", "owns") => Some("use `code = [impl.Glob(\"...\")]` instead"),
        ("Component" | "Extern", "external") => {
            Some("declare external dependencies with `ael.Extern(\"<id>\")` instead")
        }
        ("Component", "visibility") => {
            Some("remove `visibility` and declare boundaries with `forbids` instead")
        }
        ("Component", "consumes") => Some("move interface references into `uses` instead"),
        ("Component" | "Extern", "runtime") => {
            Some("remove `runtime`; declare runtime rules as an `ael.Invariant`")
        }
        ("Interface", "delivery") => Some(
            "remove `delivery` and declare delivery guarantees as an `ael.Invariant` in `preserves`",
        ),
        ("State" | "Operation", "component") => Some("use `owner` instead"),
        ("State", "form" | "persistence" | "concurrency" | "consistency" | "invalidation") => Some(
            "use `guarantees = { durability = \"...\", isolation = \"...\" }` (and `freshness` with `derived_from`) instead",
        ),
        ("Phase", "title") => Some(
            "remove `title`; pass the phase name as the argument to `ael.Phase(\"<name>\")` and describe it in `statement`",
        ),
        ("Operation", "interface") => Some("use `exposed_on` instead"),
        ("Operation" | "Flow", "effects") => {
            Some("remove `effects` and declare an `ael.Invariant` instead")
        }
        ("Flow", "mode") => Some("remove `mode`; `recovers` stays optional"),
        ("Flow", "trigger" | "watches") => Some("use `triggered_by` instead"),
        ("Invariant", "category") => {
            Some("remove `category`; `lint/unverified-invariant` checks every `Invariant`")
        }
        ("Invariant", "when") => Some("use `holds_in` with an `ael.Regime` extension instead"),
        ("Requirement" | "Operation" | "Flow", "when") => {
            Some("remove `when`; state runtime conditions with `holds_in` on an `ael.Invariant`")
        }
        ("Requirement" | "Invariant", "bounds") => {
            Some("state numeric limits in `statement` and bind a benchmark in `binds`")
        }
        ("Decision", "governs") => Some("use `affects` instead"),
        ("Tradeoff", "via") => Some("use `through` instead"),
        ("TradeoffSide", "measures") => Some("state numeric limits in `statement` instead"),
        ("Assumption", "status") => Some(
            "remove `status`; list this assumption in `Change.motivated_by` when challenging it",
        ),
        ("Symbol", "file") => {
            Some("remove `file`; qualify the symbol name or bind `impl.File(...)` instead")
        }
        ("Change", "base_rev") => Some("use `base` instead"),
        _ => None,
    }
}

fn attr_hint(container: &str, attr: &str) -> Option<&'static str> {
    match (container, attr) {
        ("module 'ael'", "Constraint") => Some(
            "use `ael.Invariant` (for runtime properties) or `ael.Requirement` (for other obligations)",
        ),
        ("module 'ael'", "Measure" | "Bound") => {
            Some("state numeric limits in `statement` and bind a benchmark in `binds`")
        }
        ("module 'ael'", "Config" | "ConfigGate") => {
            Some("extend `ael.Regime` in `.ael/ext/` and use `holds_in` on an `ael.Invariant`")
        }
        ("module 'ael'", "Forbid") => Some(
            "pass `per` or `reason` directly on `ref.Component(..., per = ..., reason = ...)` in `forbids`",
        ),
        ("module 'ael'", "Use") => Some(
            "pass `purpose` directly on `ref.Component(..., purpose = ...)` or `ref.Interface(..., purpose = ...)` in `uses`",
        ),
        ("module 'ael'", "EffectSpec") => {
            Some("remove `EffectSpec` and declare an `ael.Invariant` instead")
        }
        ("module 'ael'", "FlowMode") => Some("remove `FlowMode`; `Flow` no longer has `mode`"),
        ("module 'ael'", "AssumptionStatus") => {
            Some("remove `AssumptionStatus`; list assumptions in `Change.motivated_by` instead")
        }
        ("module 'ael'", "InvariantCategory") => {
            Some("remove `InvariantCategory`; `Invariant` no longer has `category`")
        }
        ("module 'ael.impl'", "symbol") => Some("use `impl.Symbol(...)` instead"),
        ("module 'ael.impl'", "file") => Some("use `impl.File(...)` instead"),
        ("module 'ael.impl'", "glob") => Some("use `impl.Glob(...)` instead"),
        ("module 'ael.impl'", "package") => Some("use `impl.Package(...)` instead"),
        ("module 'ael.impl'", "label") => {
            Some("remove `impl.label`; bind a test or function in `verifiers` instead")
        }
        ("module 'ael.ref'", "component") => Some("use `ref.Component(...)` instead"),
        ("module 'ael.ref'", "extern") => Some("use `ref.Extern(...)` instead"),
        ("module 'ael.ref'", "interface") => Some("use `ref.Interface(...)` instead"),
        ("module 'ael.ref'", "state") => Some("use `ref.State(...)` instead"),
        ("module 'ael.ref'", "operation") => Some("use `ref.Operation(...)` instead"),
        ("module 'ael.ref'", "flow") => Some("use `ref.Flow(...)` instead"),
        ("module 'ael.ref'", "requirement") => Some("use `ref.Requirement(...)` instead"),
        ("module 'ael.ref'", "invariant") => Some("use `ref.Invariant(...)` instead"),
        ("module 'ael.ref'", "decision") => Some("use `ref.Decision(...)` instead"),
        ("module 'ael.ref'", "tradeoff") => Some("use `ref.Tradeoff(...)` instead"),
        ("module 'ael.ref'", "assumption") => Some("use `ref.Assumption(...)` instead"),
        ("module 'ael.ref'", "phase") => Some("use `ref.Phase(...)` instead"),
        ("module 'ael.ref'", "constraint" | "Constraint") => {
            Some("use `ref.Invariant(...)` or `ref.Requirement(...)` instead")
        }
        ("module 'ael.ref'", "measure" | "Measure") => {
            Some("remove `ref.Measure`; state numeric limits in `statement` instead")
        }
        ("module 'ael.ref'", "config" | "Config") => {
            Some("remove `ref.Config`; extend `ael.Regime` and use `holds_in` instead")
        }
        ("module 'packs.security'", "Label") => {
            Some("use `security.Bind` inside the entity's `binds = [...]` list instead")
        }
        ("ComponentRef", "operation") => Some("use `ref.Operation(\"<id>\")` instead"),
        ("ComponentRef", "state") => Some("use `ref.State(\"<id>\")` instead"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::apply;

    #[test]
    fn replaces_kcl_fuzzy_suggestion_with_migration_hint() {
        assert_eq!(
            apply("Cannot add member 'via' to schema 'Tradeoff', did you mean '[\"id\"]'?"),
            "Cannot add member 'via' to schema 'Tradeoff'; use `through` instead"
        );
        assert_eq!(
            apply(
                "attribute 'symbol' not found in 'module 'ael.impl'', did you mean '[\"Symbol\"]'?"
            ),
            "attribute 'symbol' not found in 'module 'ael.impl''; use `impl.Symbol(...)` instead"
        );
    }

    #[test]
    fn preserves_unmatched_messages_and_real_typo_suggestions() {
        let typo = "Cannot add member 'titl' to schema 'Component', did you mean '[\"title\"]'?";
        assert_eq!(apply(typo), typo);

        // `via` is valid on `Transition` and only removed on `Tradeoff`.
        let wrong_schema = "Cannot add member 'via' to schema 'Component'";
        assert_eq!(apply(wrong_schema), wrong_schema);
    }
}
