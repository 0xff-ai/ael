# Bindings and verifiers

`impl.Bind` connects specification claims to repository files, symbols, `@ael-label` comments, tests, and declared verification gaps.

## Binding fields

- `owns`: repo-relative globs or `impl.file(...)` paths assigning production files to a `Component`. Use `/` separators on all platforms without leading `./` or `/`. An `owns` glob matching zero files fails `bind/broken-anchor`.
- `code`: `impl.symbol(...)`, `impl.file(...)`, or `impl.label(...)` anchors pointing to the implementation of a component, operation, state, or invariant.
- `packages`: external package names owned by an `external = True` component for checking third-party imports.
- `verified_by`: test anchors proving a claim. Bind the smallest existing test symbol or `@ael-label` section that would fail if the claim broke, and state the exact assertion in `purpose`.
- `unverified`: `impl.Gap { reason = "..." }` entries recording known untested regressions alongside any existing `verified_by` entries.

## Finding anchors

Run `ael scan --path <file> --anchors` to list exact symbol names and `@ael-label` anchors the language pack indexes for a file.

```kcl
import ael.impl
import ael.ref

impl.Bind(ref.component("ledger")) {
    owns = [impl.glob("src/ledger/**")]
    code = [impl.symbol("posting::Ledger")]
}

impl.Bind(ref.invariant("balanced_double_entry")) {
    verified_by = [
        impl.symbol(
            "settlement::rejects_unbalanced_entry",
            purpose = "Submits unequal totals and asserts that the journal length stays unchanged.",
        )
    ]
}
```

## Limits

- `ael check` verifies that `verified_by` anchors resolve and checks pinned verifier hashes. It never executes tests.
- Run bound tests with the project's test runner and report whether they ran.
- See `ael doc impl.Bind` for the full schema and `ael doc languages` for per-language symbol and test naming rules.
