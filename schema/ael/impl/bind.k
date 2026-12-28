"""Implementation bindings — Code anchors, external packages, verifiers, and gaps.

Import via `import ael.impl` and construct targets with `impl.symbol(...)`, `impl.label(...)`,
`impl.file(...)`, `impl.glob(...)`, and `impl.package(...)`.
"""
import ael

schema Glob:
    """Repo-relative path glob claiming source files for a `Component` (`impl.glob(...)`; longest literal prefix wins)."""
    kind: "glob" = "glob"
    pattern: str # Repo-relative glob with `/` separators (e.g. `"crates/storage/src/**"`; no `./` or `/`).
    purpose?: str # What the files under this glob provide. Write it here, not in the entity `description`, so the note stays tied to its anchor.

    check:
        len(pattern) > 0, "Glob pattern must be non-empty"
        len(purpose) > 0 if purpose, "Glob purpose must be non-empty when specified"

schema Symbol:
    """Tree-sitter AST symbol anchor (`impl.symbol(...)`); prefer qualified names like `"wal::append"` or `"pkg.Handler"`."""
    kind: "symbol" = "symbol"
    name: str # Symbol name or qualified suffix (`::` or `.` for Go/Python/TS), unique in scope. A symbol in `code` is looked up in the component's own files first. When nothing matches there, every production file is searched, so it can name code in a file another component claims. A method needs at least `Type::method`; a bare method name never matches.
    file?: str # Repo-relative file to search in. Use it only to pick between declarations that no longer name tells apart.
    purpose?: str # What this symbol does for the entity: guard, entrypoint, state holder or regression test. Write it here, not in the entity `description`, so the note stays tied to its anchor.

    check:
        len(name) > 0, "Symbol name must be non-empty"
        len(file) > 0 if file, "Symbol file must be non-empty when specified"
        len(purpose) > 0 if purpose, "Symbol purpose must be non-empty when specified"

schema Label:
    """Inline `@ael-label <tag>` source marker anchor (`impl.label(...)`) hashed into `.ael/ael.pins`.

    Inside a function, a label covers that function. Above a top-level item, it covers that item. Changes to comments do not count.
    """
    kind: "label" = "label"
    tag: str # Exact tag matching `// @ael-label <tag>` (or `# @ael-label <tag>` in Python).
    purpose?: str # What the labeled section enforces. Write it here, not in the entity `description`, so the note stays tied to its anchor.

    check:
        len(tag) > 0, "Label tag must be non-empty"
        len(purpose) > 0 if purpose, "Label purpose must be non-empty when specified"

schema File:
    """Exact repo-relative file anchor (`impl.file(...)`) for non-AST assets or whole-file proofs."""
    kind: "file" = "file"
    path: str # Repo-relative file path with forward slashes (e.g. `"Cargo.toml"`). It must be a regular file. A path or symlink that leaves the repository is rejected.
    purpose?: str # What this file provides or verifies; for a test file, name the exact test or assertion. Write it here, not in the entity `description`, so the note stays tied to its anchor.

    check:
        len(path) > 0, "File path must be non-empty"
        len(purpose) > 0 if purpose, "File purpose must be non-empty when specified"

schema Package:
    """External package, crate, or module specifier (`impl.package(...)`) for an `Extern`."""
    kind: "package" = "package"
    name: str # Package, crate, or module specifier (e.g. `"@tanstack/react-query"`).
    purpose?: str # What this external dependency provides. Write it here, not in the entity `description`, so the note stays tied to its anchor.

    check:
        len(name) > 0, "Package name must be non-empty"
        len(purpose) > 0 if purpose, "Package purpose must be non-empty when specified"

# Construct a `Glob` territory pattern for `impl.Bind.code` (e.g. `impl.glob("crates/foo/src/**")`).
glob = lambda pattern: str, purpose: str = "" -> Glob {
    Glob {
        pattern = pattern
        if purpose:
            purpose = purpose
    }
}

# Construct a `Symbol` anchor for `impl.Bind.code` or `impl.Bind.verifiers` (e.g. `impl.symbol("mod::fn")` or `impl.symbol("fn", "src/a.rs")`).
symbol = lambda name: str, file: str = "", purpose: str = "" -> Symbol {
    Symbol {
        name = name
        if file:
            file = file
        if purpose:
            purpose = purpose
    }
}

# Construct an exact `File` anchor for `impl.Bind.code` or `impl.Bind.verifiers` (e.g. `impl.file("Cargo.toml")`).
file = lambda path: str, purpose: str = "" -> File {
    File {
        path = path
        if purpose:
            purpose = purpose
    }
}

# Construct an inline `@ael-label <tag>` anchor for `impl.Bind.code` or `impl.Bind.verifiers` (e.g. `impl.label("wal-fsync")`).
label = lambda tag: str, purpose: str = "" -> Label {
    Label {
        tag = tag
        if purpose:
            purpose = purpose
    }
}

# Construct an external `Package` specifier for an `Extern`'s `impl.Bind.code` (e.g. `impl.package("@tanstack/react-query")`).
package = lambda name: str, purpose: str = "" -> Package {
    Package {
        name = name
        if purpose:
            purpose = purpose
    }
}

schema Gap:
    """Describe what is untested and what regression could escape."""
    reason: str # What remains untested and what regression could escape.

    check:
        len(reason.strip()) > 0, "Gap reason must be non-blank"

schema Bind[ref: ael.Ref]:
    """Attaches code anchors, verifiers, or declared gaps to an entity.

    Multiple `impl.Bind` blocks on the same `ref` merge deterministically; `ael check` resolves the anchors and `ael pin` records them.

    When several blocks target one entity, their lists are joined and duplicates are dropped.

    Examples
    --------
    ```kcl
    impl.Bind(ref.component("storage")) { code = [impl.glob("crates/storage/src/**")] }
    impl.Bind(ref.component("tanstack_query")) { code = [impl.package("@tanstack/react-query")] }
    impl.Bind(ref.invariant("wal_before_ack")) { verifiers = [impl.symbol("wal_tests::fsync_before_ack")] }
    ```
    """
    target: ael.Ref = ref
    code?: [Symbol | Label | File | Glob | Package] # What in the codebase realizes this entity. A `Component` accepts `impl.glob`, `impl.file`, and `impl.symbol`; an `Extern` accepts `impl.package`; `Interface`, `State`, `Operation`, and `Flow` accept `impl.symbol`, `impl.file`, and `impl.label`. Component code globs claim repo files; unclaimed files fail `bind/unbound-file`.
    verifiers?: [Symbol | Label | File] # Tests, property tests, benchmarks, or proofs that verify this entity. A symbol resolves in any indexed file, ignored test files included, and a file anchor may name any file in the repository. A label is looked up only in files that are not ignored, and only in those claimed by the components tied to this entity when there are any.
    gaps?: [Gap] # May coexist with `verifiers` to describe partial coverage.

    check:
        target.kind in ["requirement", "invariant", "operation"] if gaps != Undefined, "impl.Bind.gaps requires a requirement, invariant or operation"
        (gaps and len(gaps) > 0) or (code and len(code) > 0) or (verifiers and len(verifiers) > 0), "impl.Bind must declare at least one non-empty binding field"
        target.kind in ["component", "interface", "state", "operation", "flow"] if (code and len(code) > 0), "impl.Bind.code is only valid on architecture or behavior targets"
