"""Implementation bindings — File ownership, external packages, code anchors, and verifiers.

Import via `import ael.impl` and construct targets with `impl.glob(...)`, `impl.symbol(...)`, `impl.file(...)`, and `impl.label(...)`.
"""
import ael

schema Glob:
    """Claim source files for a `Component` with `impl.glob(...)`. Use a repo-relative pattern. The longest literal prefix wins."""
    kind: "glob" = "glob"
    pattern: str # Repo-relative glob with `/` separators (e.g. `"crates/storage/src/**"`; no `./` or `/`).
    purpose?: str # Explain a distinct role of these files if the glob and owner leave it unclear.

    check:
        len(pattern) > 0, "Glob pattern must be non-empty"
        len(purpose) > 0 if purpose, "Glob purpose must be non-empty when specified"

schema Symbol:
    """Bind an indexed symbol with `impl.symbol(...)`. Prefer a qualified name like `"wal::append"` or `"pkg.Handler"`."""
    kind: "symbol" = "symbol"
    name: str # Symbol name or qualified suffix (`::` or `.` for Go/Python/TS), unique in scope. A method needs at least `Type::method`; a bare method name never matches.
    file?: str # Repo-relative file to search in. Use it to pick between duplicate names, or to anchor code in a file another component owns.
    purpose?: str # Distinguish this symbol's role from other anchors. For a test, name the observation that catches the regression.

    check:
        len(name) > 0, "Symbol name must be non-empty"
        len(file) > 0 if file, "Symbol file must be non-empty when specified"
        len(purpose) > 0 if purpose, "Symbol purpose must be non-empty when specified"

schema Label:
    """Inline `@ael-label <tag>` source marker anchor (`impl.label(...)`) hashed into `.ael/ael.lock`.

    Inside a function, a label covers that function. Above a top-level item, it covers that item. Changes to comments do not count.
    """
    kind: "label" = "label"
    tag: str # Exact tag matching `// @ael-label <tag>` (or `# @ael-label <tag>` in Python).
    purpose?: str # Explain what this section enforces if the label alone is unclear.

    check:
        len(tag) > 0, "Label tag must be non-empty"
        len(purpose) > 0 if purpose, "Label purpose must be non-empty when specified"

schema File:
    """Bind a whole file by its exact repo-relative path with `impl.file(...)`. For a test file, name the case and observation in `purpose`. Check that the assertion covers the linked claim."""
    kind: "file" = "file"
    path: str # Repo-relative file path with forward slashes (e.g. `"Cargo.toml"`). It must be a regular file. A path or symlink that leaves the repository is rejected.
    purpose?: str # For a test file, name the case and what it actually asserts. Verify each claim that relies on the file separately.

    check:
        len(path) > 0, "File path must be non-empty"
        len(purpose) > 0 if purpose, "File purpose must be non-empty when specified"

# Construct a `Glob` territory pattern for `impl.Bind.owns` (e.g. `impl.glob("crates/foo/src/**")`).
glob = lambda pattern: str, purpose: str = "" -> Glob {
    Glob {
        pattern = pattern
        if purpose:
            purpose = purpose
    }
}

# Construct a `Symbol` anchor for `impl.Bind.code` or `verified_by` (e.g. `impl.symbol("mod::fn")` or `impl.symbol("fn", "src/a.rs")`).
symbol = lambda name: str, file: str = "", purpose: str = "" -> Symbol {
    Symbol {
        name = name
        if file:
            file = file
        if purpose:
            purpose = purpose
    }
}

# Construct an exact `File` anchor for `impl.Bind.code` or `verified_by` (e.g. `impl.file("Cargo.toml")`).
file = lambda path: str, purpose: str = "" -> File {
    File {
        path = path
        if purpose:
            purpose = purpose
    }
}

# Construct an inline `@ael-label <tag>` anchor for `impl.Bind.code` or `verified_by` (e.g. `impl.label("wal-fsync")`).
label = lambda tag: str, purpose: str = "" -> Label {
    Label {
        tag = tag
        if purpose:
            purpose = purpose
    }
}

schema Bind[ref: ael.Ref]:
    """Attaches file ownership, external packages, code anchors, or verifiers to an entity.

    When several blocks target one entity, their lists are joined and duplicates are dropped. `ael check` resolves the anchors and `ael lock` records them.

    Examples
    --------
    ```kcl
    impl.Bind(ref.component("storage")) { owns = [impl.glob("crates/storage/src/**")] }
    impl.Bind(ref.invariant("wal_before_ack")) { verified_by = [impl.symbol("wal_tests::fsync_before_ack")] }
    ```
    """
    target: ael.Ref = ref
    owns?: [Glob] # File globs claiming repo files (non-external `Component` targets only; unowned files fail `bind/unowned-file`).
    packages?: [str] # Import specifiers for an external `Component`, in addition to its ID.
    code?: [Symbol | File | Label] # Live code anchors (valid on `Component`, `Interface`, `State`, `Operation`, `Flow`, `Config`). A symbol or label is looked up in the files owned by this entity's component, or by its nearest ancestor with `owns`. With none, as for an interface or a flow, every file that is not ignored is searched. A file anchor may name any file in the repository.
    verified_by?: [Symbol | File | Label] # Read the assertion. If the test could pass while the guarantee fails, leave it unbound and report the gap. AEL resolves anchors without running tests. Symbols resolve in indexed files, including ignored tests. File anchors can name any repo file. A label is looked up only in files that are not ignored. If the entity has related components, only their files are searched for the label.

    check:
        (owns and len(owns) > 0) or (packages and len(packages) > 0) or (code and len(code) > 0) or (verified_by and len(verified_by) > 0), "impl.Bind must declare at least one non-empty binding field"
        target.kind == "component" if (owns and len(owns) > 0), "impl.Bind.owns is only valid on component targets"
        target.kind in ["component", "interface", "state", "operation", "flow", "config"] if (code and len(code) > 0), "impl.Bind.code is only valid on architecture or behavior targets"
