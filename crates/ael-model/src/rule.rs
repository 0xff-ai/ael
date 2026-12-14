//! Canonical AEL rule registry, categories, default severities, waivability, and guidance.

use std::fmt;
use std::str::FromStr;

use crate::diagnostics::Severity;
use crate::entity::ModelParseError;
use strum::{AsRefStr, Display, EnumString, IntoStaticStr, VariantArray};

/// Top-level consolidation category for every AEL diagnostic rule.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum RuleCategory {
    /// Structural, referential, and read-only integrity of the `.ael/` spec (non-waivable errors).
    Spec,
    /// Architectural boundary, dependency, state-access, effect, invariant, and deprecation rules.
    Arch,
    /// Opt-in Security Pack trust-boundary, taint, and secret-isolation rules.
    Security,
    /// Opt-in Work Pack backlog reference, dependency-cycle, and status rules.
    Work,
    /// Static code-to-spec binding rules (`owns`, `code`, `verified_by`; errors, with `bind/unowned-file` non-waivable).
    Bind,
    /// Blocking differences against the lock or base revision.
    Drift,
    /// Non-waivable reminders to refresh the lock.
    Lock,
    /// Reminders to rerun affected verifiers.
    Verify,
    /// Lint warnings (waivable warnings; fail `--strict`).
    Lint,
}

impl RuleCategory {
    /// True if rules in this category may be waived via scoped `Change.waivers`
    /// (individual non-waivable rules such as `arch/deprecated-caller` and `bind/unowned-file` remain non-waivable).
    #[must_use]
    pub const fn is_waivable(self) -> bool {
        match self {
            Self::Spec | Self::Lock => false,
            Self::Arch
            | Self::Security
            | Self::Work
            | Self::Bind
            | Self::Drift
            | Self::Verify
            | Self::Lint => true,
        }
    }
}

macro_rules! define_rules {
    (
        $(
            $variant:ident => {
                slug: $slug:literal,
                category: $cat:ident,
                statement: $statement:literal,
                fix: $fix:literal,
                escalate: $escalate:literal,
            }
        ),+ $(,)?
    ) => {
        /// Typed identifier for every AEL diagnostic rule.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        pub enum Rule {
            $(
                #[serde(rename = $slug)]
                $variant,
            )+
        }

        impl Rule {
            /// All canonical AEL rules in category order.
            pub const ALL: [Self; 33] = [$(Self::$variant),+];

            /// Canonical human-readable rule slug (e.g. `"arch/visibility"`).
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $slug,)+
                }
            }

            /// Top-level category owning this rule.
            #[must_use]
            pub const fn category(self) -> RuleCategory {
                match self {
                    $(Self::$variant => RuleCategory::$cat,)+
                }
            }

            /// One sentence saying what this rule checks and when it fires.
            #[must_use]
            pub const fn statement(self) -> &'static str {
                match self {
                    $(Self::$variant => $statement,)+
                }
            }

            /// Actionable `(fix_in_code, escalate_hint)` guidance pair for agent diagnostics.
            #[must_use]
            pub const fn guidance(self) -> (&'static str, &'static str) {
                match self {
                    $(Self::$variant => ($fix, $escalate),)+
                }
            }
        }

        impl fmt::Display for Rule {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for Rule {
            type Err = ModelParseError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($slug => Ok(Self::$variant),)+
                    _ => Err(ModelParseError::UnknownEnumValue {
                        ty: "Rule",
                        value: s.to_string(),
                    }),
                }
            }
        }
    };
}

define_rules! {
    SpecImportIsolation => {
        slug: "spec/import-isolation",
        category: Spec,
        statement: "Fires when a `.ael/` file imports a sibling subsystem, a root file imports a subsystem, a live file imports `changes/`, or a relative import leaves `.ael/`; `ext`, `kcl.mod` dependencies and the KCL packages `base64`, `math`, `net`, `regex` and `units` may always be imported.",
        fix: "Remove sibling subsystem or `changes/*` imports from live `.ael/` files and reference targets via `import ael.ref` (or `import ext`) instead.",
        escalate: "Escalate only if two subsystems must be merged or refactored into a shared parent subsystem.",
    },
    SpecUnresolvedRef => {
        slug: "spec/unresolved-ref",
        category: Spec,
        statement: "Fires when a reference names an entity that does not exist: an entity field, the target of an `impl.Bind` or `security.Label`, a `sanitizes` entry, or a `Change`'s `motivated_by`, `deprecates` or waiver `scope`.",
        fix: "Fix the misspelled or missing entity reference so every target resolves to an existing entity.",
        escalate: "Escalate if an entity was intentionally removed and downstream specs need redesign.",
    },
    SpecDuplicateId => {
        slug: "spec/duplicate-id",
        category: Spec,
        statement: "Fires when two entities of one kind share an `id`, or when two active `Change`s share an `id`.",
        fix: "Rename the duplicate entity ID or Change ID so every identifier is unique within its kind.",
        escalate: "Escalate if two definitions represent the same concept and should be merged.",
    },
    SpecInvalidBind => {
        slug: "spec/invalid-bind",
        category: Spec,
        statement: "Fires when a binding does not fit its target: `owns` on an external component, `packages` on an internal one, `sanitizes` on an invariant that is not `security` or `safety`, or two `security.Label`s giving one entity different `privilege`, `integrity` or `confidentiality`.",
        fix: "Use `owns` on internal components and `packages` on external components. Use `sanitizes` with security or safety invariants and resolve conflicting scalar security bindings.",
        escalate: "Escalate if the target entity's external status, invariant category, or security privilege/classification needs a design decision.",
    },
    SpecInvalidWaiver => {
        slug: "spec/invalid-waiver",
        category: Spec,
        statement: "Fires when a `Change` waiver does not name exactly one waivable rule slug, or its `scope` is empty.",
        fix: "Name one waivable rule slug per waiver (`ael doc rules` lists them). Not waivable: `spec/*`, `arch/deprecated-caller`, `bind/unowned-file`, `drift/verifier-modified`, `drift/label-modified`, `lock/needs-update`.",
        escalate: "Ask a maintainer to fix the underlying violation in the design instead of waiving it.",
    },
    SpecConfigGate => {
        slug: "spec/config-gate",
        category: Spec,
        statement: "Fires when a `when` gate's `any_of` lists a value missing from the target `Config`'s `values`; a `Config` with no `values` accepts any value.",
        fix: "Update the `when` ConfigGate `any_of` to reference only values declared in the target `Config.values`.",
        escalate: "Escalate if a new configuration mode needs to be added to `Config.values`.",
    },
    SpecSchema => {
        slug: "spec/schema",
        category: Spec,
        statement: "Fires when a `.ael/` file fails to parse, fails KCL type checking, or breaks a schema's `check:` block.",
        fix: "Fix the KCL syntax, type, or schema `check:` violation at the reported `.ael/` file and line.",
        escalate: "Escalate if an ontology schema constraint or repo-local extension definition needs a design change.",
    },
    SpecInvalidDependency => {
        slug: "spec/invalid-dependency",
        category: Spec,
        statement: "Fires when a component names one target twice in `uses` or `forbids`, uses a target `via` an interface that the target's subtree does not implement, or lists `parts` that the target's subtree does not own.",
        fix: "Remove duplicate targets in `Component.uses` or `Component.forbids`, ensure every `Use.via` interface is implemented by the target component's subtree, and ensure every `Use.parts` entity is owned by the target component's subtree.",
        escalate: "Ask the owner for review if the target component's `implements` interfaces or ownership boundaries need to change.",
    },
    SpecReadonly => {
        slug: "spec/readonly",
        category: Spec,
        statement: "Fires when a file under `.ael/` (outside `.ael/.gen/`) differs from a base that contains `.ael/`, or is untracked there, and the change was not accepted with `ael check --allow-spec-edit`, the pre-commit prompt, or an authorized hook session.",
        fix: "Revert edits or untracked files under `.ael/**` (outside `.ael/.gen/**`). `.ael/` is read-only when the base contains it.",
        escalate: "Ask a maintainer to review intentional `.ael/` changes. They can accept them with `ael check --allow-spec-edit`, `git -c ael.allowSpecEdit=true commit`, or a human-launched Claude Code hook session with `AEL_ALLOW_SPEC_EDIT=1`.",
    },
    ArchVisibility => {
        slug: "arch/visibility",
        category: Arch,
        statement: "Fires when an entity outside an `internal` component's parent subtree reaches that component or its descendants through `uses`, `uses` parts, `calls`, `reads`, `writes` or `derived_from`.",
        fix: "Route the cross-boundary dependency through a `public` component API or move the caller inside the target's parent subtree.",
        escalate: "Ask the owner for review if the target component's `visibility` should be promoted or boundaries redrawn.",
    },
    ArchForbiddenDep => {
        slug: "arch/forbidden-dep",
        category: Arch,
        statement: "Fires when a component, one of its operations, or a source file it owns depends on a component that it or an ancestor `forbids`, or on a descendant of one, through `uses`, `calls`, `reads`, `writes` or an import.",
        fix: "Eliminate the direct `uses`, `calls`, `reads`, `writes`, or source import into the forbidden component, routing through an allowed intermediary if needed.",
        escalate: "Escalate if the dependency is structurally required and a `forbids` edge or `Change` waiver must be revised.",
    },
    ArchUndeclaredCall => {
        slug: "arch/undeclared-call",
        category: Arch,
        statement: "Fires when an operation calls an operation of another component that its own component does not list in `uses`; an import added since the base revision that reaches such a component is a warning when `uses` is not empty.",
        fix: "Route the call through an already-declared dependency or refactor the operation into the owning component.",
        escalate: "Escalate to add the missing `uses` edge on the calling component if the cross-component dependency is intentional.",
    },
    ArchStateAccess => {
        slug: "arch/state-access",
        category: Arch,
        statement: "Fires when an operation of another component reads `owner_only` state or writes state that is not `shared_write`, or when a component lists another component's `owner_only` state in `uses` parts.",
        fix: "Replace direct foreign state access with an operation call exposed by the owning component.",
        escalate: "Escalate if `State.access` should legitimately be widened to `shared_read` or `shared_write`.",
    },
    SecurityTaint => {
        slug: "security/taint",
        category: Security,
        statement: "Fires when `[ael] packs` enables `security` and untrusted input reaches a privileged operation or is written to `validated` or `trusted` state, or an untrusted component reaches `secret` state or interfaces, without passing an operation that `sanitizes` an in-scope `security` or `safety` invariant.",
        fix: "Insert or route through a sanitizer operation declaring `security.Label(ref.component(\"<comp>\").operation(\"<op>\")) { sanitizes = [ref.invariant(\"<id>\")] }` on an in-scope `security` or `safety` invariant before privileged execution or trusted state writes, and keep secrets out of untrusted components.",
        escalate: "Ask for a security review if `security.Label` privilege, integrity, confidentiality, or sanitizer assignments are wrong.",
    },
    ArchForbiddenEffect => {
        slug: "arch/forbidden-effect",
        category: Arch,
        statement: "Fires when an operation or flow lists an effect in `effects.forbids` and something it runs has that effect, through `calls`, flow `steps`, nested flows or `on_error` handlers.",
        fix: "Remove operations or nested flows with effects listed in `effects = { forbids = [...] }` from the operation's call graph or the flow's execution/`on_error` recovery path, or replace them with compliant operations.",
        escalate: "Escalate if the `effects.forbids` list should be relaxed or a `Change` waiver is needed during migration.",
    },
    ArchInvariantCoverage => {
        slug: "arch/invariant-coverage",
        category: Arch,
        statement: "Fires when an invariant declares a `scope` but no in-scope component, interface, state, operation or flow lists it in `preserves`, and no in-scope operation `sanitizes` it.",
        fix: "Ensure at least one in-scope `Component`, `Interface`, `State`, `Operation`, or `Flow` explicitly declares `preserves = [ref.invariant(\"<id>\")]` (or an in-scope `Operation` declares `security.Label(...) { sanitizes = [ref.invariant(\"<id>\")] }`).",
        escalate: "Escalate if the invariant's scope is obsolete or no component owns enforcement.",
    },
    ArchDeprecatedCaller => {
        slug: "arch/deprecated-caller",
        category: Arch,
        statement: "Fires when the spec adds a reference to an entity that an active `Change` lists in `deprecates`, compared with that `Change`'s `base`, or when that `base` fails to compile.",
        fix: "Remove the newly introduced inbound reference to the deprecated entity while the active `Change.deprecates` ratchet is in effect.",
        escalate: "Escalate if the deprecated entity must be undeprecated or the active `Change` revised.",
    },
    BindUnownedFile => {
        slug: "bind/unowned-file",
        category: Bind,
        statement: "Fires when a source file that `[ael] ignore` does not exclude matches no component's `owns` glob.",
        fix: "Assign the source file to an owning `impl.Bind(ref.component(\"<id>\")) { owns = [impl.glob(\"...\")] }` glob or move the file inside an existing component's owned paths.",
        escalate: "Ask the owner for review if a new component or `[ael] ignore` pattern in `.ael/kcl.mod` is required.",
    },
    BindBrokenAnchor => {
        slug: "bind/broken-anchor",
        category: Bind,
        statement: "Fires when an `owns` glob matches no source file, or a `code` anchor (`impl.symbol`, `impl.file` or `impl.label`) matches nothing in the owning component's files or, for a symbol, more than one declaration.",
        fix: "Restore the expected source symbol/file/label or update the missing/ambiguous `impl.Bind(...) { code = [...] }` entry so it resolves uniquely within the owning component.",
        escalate: "Ask the owner for review if public symbols or `.ael/` anchors need intentional updates.",
    },
    BindMissingVerifier => {
        slug: "bind/missing-verifier",
        category: Bind,
        statement: "Fires when a `verified_by` entry (`impl.symbol`, `impl.label` or `impl.file`) matches no test, label or file, or a symbol matches more than one declaration.",
        fix: "Add or restore the missing `impl.Bind(...) { verified_by = [...] }` verifier (`impl.symbol(...)`, `impl.label(...)`, `impl.file(...)`).",
        escalate: "Ask the owner for review if the verification strategy for the invariant or measure should change.",
    },
    DriftSignatureChanged => {
        slug: "drift/signature-changed",
        category: Drift,
        statement: "Fires when the signature of a symbol anchored in `code` differs from `.ael/ael.lock`, or, for a symbol the lock does not record, from the base revision; it is an error until a maintainer runs `ael lock`.",
        fix: "Restore the expected anchored symbol signature in code or update the contract in `.ael/` if the change is intentional.",
        escalate: "Ask the owner for review if a breaking signature change is intentional and `.ael/` contracts should be updated.",
    },
    DriftLabelModified => {
        slug: "drift/label-modified",
        category: Drift,
        statement: "Fires when code inside a bound `@ael-label` section differs from `.ael/ael.lock` or the base revision, loses its scope, or has fewer occurrences; it is an error and cannot be waived.",
        fix: "Restore the code inside the `@ael-label` section; do not wrap, bypass, or move it.",
        escalate: "If the labeled code must change, ask a maintainer to review it and run `ael lock`. This rule cannot be waived.",
    },
    DriftVerifierModified => {
        slug: "drift/verifier-modified",
        category: Drift,
        statement: "Fires when a verifier (a test or file bound in `verified_by`) was edited, moved or removed since `.ael/ael.lock` or the base revision without a matching `ael lock`; it is an error and cannot be waived.",
        fix: "Restore the bound test or proof file. To test new behavior, add a new test instead.",
        escalate: "If the verifier must change, ask a maintainer to review it and run `ael lock`. This rule cannot be waived.",
    },
    LockNeedsUpdate => {
        slug: "lock/needs-update",
        category: Lock,
        statement: "Fires when `.ael/ael.lock` is missing, when a bound code signature, verifier, or label is not in the lock, when a locked code symbol moved to another file, or when the lock records a binding the spec no longer has; it is a warning and cannot be waived.",
        fix: "No code change is needed. The lock does not record this binding yet. Do not edit `.ael/ael.lock` by hand.",
        escalate: "Ask a maintainer to review the binding and run `ael lock`. This rule cannot be waived.",
    },
    VerifyRerunRequired => {
        slug: "verify/rerun-required",
        category: Verify,
        statement: "Fires when lines changed since the base revision fall inside code anchored to an entity that `preserves` or `sanitizes` an invariant, so that invariant's verifiers should be rerun.",
        fix: "Check that the changed code still upholds this invariant, and run its verifiers.",
        escalate: "If the invariant contract itself changed, update `.ael/` and refresh `.ael/ael.lock` after owner review.",
    },
    LintOrphanRequirement => {
        slug: "lint/orphan-requirement",
        category: Lint,
        statement: "Fires when no component, operation or flow lists a `Requirement` in `satisfies`.",
        fix: "Link the `Requirement` to at least one `Component`, `Operation`, or `Flow` via `satisfies`.",
        escalate: "Escalate if the requirement is obsolete and should be removed from `.ael/`.",
    },
    LintUnverifiedInvariant => {
        slug: "lint/unverified-invariant",
        category: Lint,
        statement: "Fires when a `safety` or `security` invariant has neither `verified_by` nor `unverified` in any `impl.Bind`.",
        fix: "Attach at least one verifier via `impl.Bind(ref.invariant(\"<id>\")) { verified_by = [impl.symbol(\"...\")] }` (or `impl.label`/`impl.file`) to the safety/security `Invariant`, or document the missing coverage with `unverified = [impl.Gap { reason = \"...\" }]`.",
        escalate: "Escalate if the invariant category or verification strategy should be reconsidered.",
    },
    LintUnverifiedMeasure => {
        slug: "lint/unverified-measure",
        category: Lint,
        statement: "Fires when a `Measure` that a quantitative bound refers to has no `verified_by` entry in any `impl.Bind`.",
        fix: "Attach at least one benchmark or other verifier via `impl.Bind(ref.measure(\"<id>\")) { verified_by = [impl.symbol(\"...\")] }` (or `impl.label`/`impl.file`) to the bounded `Measure`.",
        escalate: "Escalate if the quantitative bound or measurement strategy should be reconsidered.",
    },
    LintChallengedAssumption => {
        slug: "lint/challenged-assumption",
        category: Lint,
        statement: "Fires when an `Assumption` has status `challenged` and no active `Change` lists it in `motivated_by`.",
        fix: "Create or link an active `Change` motivated by the challenged `Assumption`, or resolve the assumption challenge.",
        escalate: "Ask the owner to decide whether to accept the broken assumption or migrate away from it.",
    },
    WorkDuplicateId => {
        slug: "work/duplicate-id",
        category: Work,
        statement: "Fires when two `work.Milestone`s or two `work.Item`s share an `id`.",
        fix: "Rename the duplicate `work.Milestone` or `work.Item` slug so every identifier is unique within its kind.",
        escalate: "Escalate if two backlog items represent the same piece of work and should be merged.",
    },
    WorkUnresolvedRef => {
        slug: "work/unresolved-ref",
        category: Work,
        statement: "Fires when a `work.Item` references a missing `ael.Entity` in `targets`/`motivated_by`, a missing `work.Milestone` in `milestone`, or a missing `work.Item` in `depends_on`.",
        fix: "Update the misspelled or stale reference so it points to an existing entity, milestone, or work item.",
        escalate: "Escalate if the referenced architectural entity was removed and the work item is now obsolete.",
    },
    WorkDepCycle => {
        slug: "work/dep-cycle",
        category: Work,
        statement: "Fires when `work.Item.depends_on` links form a dependency cycle.",
        fix: "Break the cycle in `work.Item.depends_on` so work dependencies form a DAG.",
        escalate: "Escalate to re-scope the mutually dependent work items.",
    },
    WorkStatusMismatch => {
        slug: "work/status-mismatch",
        category: Work,
        statement: "Fires when a `done` `work.Item` still depends on a non-`done` item, or a `ready`/`in_progress` item depends on a `blocked` or `deferred` item.",
        fix: "Update the work item or its dependency statuses so downstream status does not contradict upstream blockers.",
        escalate: "Escalate if the dependency link is no longer required.",
    },
}

impl Rule {
    /// True iff diagnostics for this rule may be exempted by a scoped `Change.waivers` entry.
    #[must_use]
    pub const fn is_waivable(self) -> bool {
        match self {
            Self::ArchDeprecatedCaller
            | Self::BindUnownedFile
            | Self::DriftVerifierModified
            | Self::DriftLabelModified => false,
            _ => self.category().is_waivable(),
        }
    }

    /// Default diagnostic [`Severity`] for this rule.
    #[must_use]
    pub const fn default_severity(self) -> Severity {
        match self.category() {
            RuleCategory::Work if matches!(self, Self::WorkStatusMismatch) => Severity::Warning,
            RuleCategory::Spec
            | RuleCategory::Arch
            | RuleCategory::Security
            | RuleCategory::Work
            | RuleCategory::Bind
            | RuleCategory::Drift => Severity::Error,
            RuleCategory::Lock | RuleCategory::Verify | RuleCategory::Lint => Severity::Warning,
        }
    }
}
