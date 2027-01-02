"""Implementation bindings — Code anchors, external packages, verifiers, and gaps.

Import via `import ael.impl` and write anchors as `impl.Symbol("<name>")`,
`impl.File("<path>")`, `impl.Glob("<pattern>")`, and `impl.Package("<name>")`. Each takes one argument.
A `purpose` goes in the block: `impl.File("Cargo.toml") {purpose = "Pins the format version."}`.
"""
import ael

schema Glob[glob: str]:
    """Repo-relative path glob claiming source files for a `Component` (`impl.Glob`; longest literal prefix wins)."""
    kind: "glob" = "glob"
    pattern: str = glob # Repo-relative glob with `/` separators (e.g. `"crates/storage/src/**"`; no `./` or `/`).
    purpose?: str # What the files under this glob provide. Write it here, not in the entity `description`, so the note stays tied to its anchor.

    check:
        len(pattern.strip()) > 0, "Glob pattern must be non-empty"
        pattern == glob if not isnullish(glob), "`impl.Glob` takes the pattern as its argument: remove `pattern` from the block"
        len(purpose.strip()) > 0 if not isnullish(purpose), "Glob purpose must be non-empty when specified"

schema Symbol[symbol: str]:
    """Tree-sitter AST symbol anchor (`impl.Symbol`); write the short name, and qualify it (`"wal::append"`, `"pkg.Handler"`) only when AEL reports an ambiguity."""
    kind: "symbol" = "symbol"
    name: str = symbol # Symbol name or qualified suffix (`::` or `.` for Go/Python/TS), unique in scope. A symbol in `code` is looked up in the component's own files first. When nothing matches there, every production file is searched, so it can name code in a file another component claims. A method needs at least `Type::method`; a bare method name never matches. When AEL reports that no name is unique, bind `impl.File` instead.
    purpose?: str # What this symbol does for the entity: guard, entrypoint, state holder or regression test. Write it here, not in the entity `description`, so the note stays tied to its anchor.

    check:
        len(name.strip()) > 0, "Symbol name must be non-empty"
        name == symbol if not isnullish(symbol), "`impl.Symbol` takes the name as its argument: remove `name` from the block"
        len(purpose.strip()) > 0 if not isnullish(purpose), "Symbol purpose must be non-empty when specified"

schema File[file: str]:
    """Exact repo-relative file anchor (`impl.File`) for non-AST assets or whole-file proofs."""
    kind: "file" = "file"
    path: str = file # Repo-relative file path with forward slashes (e.g. `"Cargo.toml"`). It must be a regular file. A path or symlink that leaves the repository is rejected.
    purpose?: str # What this file provides or verifies; for a test file, name the exact test or assertion. Write it here, not in the entity `description`, so the note stays tied to its anchor.

    check:
        len(path.strip()) > 0, "File path must be non-empty"
        path == file if not isnullish(file), "`impl.File` takes the path as its argument: remove `path` from the block"
        len(purpose.strip()) > 0 if not isnullish(purpose), "File purpose must be non-empty when specified"

schema Package[package: str]:
    """External package, crate, or module specifier (`impl.Package`) for an `Extern`."""
    kind: "package" = "package"
    name: str = package # Package, crate, or module specifier (e.g. `"@tanstack/react-query"`).
    purpose?: str # What this external dependency provides. Write it here, not in the entity `description`, so the note stays tied to its anchor.

    check:
        len(name.strip()) > 0, "Package name must be non-empty"
        name == package if not isnullish(package), "`impl.Package` takes the name as its argument: remove `name` from the block"
        len(purpose.strip()) > 0 if not isnullish(purpose), "Package purpose must be non-empty when specified"

schema Gap:
    """Describe what is untested and what regression could escape."""
    reason: str # What remains untested and what regression could escape.

    check:
        len(reason.strip()) > 0, "Gap reason must be non-blank"

schema Bind(ael.Bind):
    """Attaches code anchors, verifiers, or declared gaps to the entity that lists it in `binds`.

    `ael check` resolves the anchors and `ael pin` records them. An entity has at most one `impl.Bind`.

    Examples
    --------
    ```kcl
    ael.Component("storage") {
        title = "Storage"
        statement = "Persists entries in an append-only log."
        binds = [impl.Bind {code = [impl.Glob("crates/storage/src/**")]}]
    }
    ael.Extern("tanstack_query") {
        title = "TanStack Query"
        statement = "Caches server responses in the browser."
        binds = [impl.Bind {code = [impl.Package("@tanstack/react-query")]}]
    }
    ael.Invariant("wal_before_ack") {
        title = "WAL before acknowledgement"
        statement = "Every acknowledged write is already in the log on disk."
        scope = [ref.Component("storage")]
        binds = [impl.Bind {verifiers = [impl.Symbol("wal_tests::fsync_before_ack")]}]
    }
    ```
    """
    pack: "impl" = "impl" # Fixed. Names the pack in the compiled output.
    code?: [Symbol | File | Glob | Package] # What in the codebase realizes this entity. A `Component` accepts `impl.Glob`, `impl.File`, and `impl.Symbol`; an `Extern` accepts `impl.Package`; `Interface`, `State`, `Operation`, and `Flow` accept `impl.Symbol` and `impl.File`. Component code globs claim repo files; unclaimed files fail `bind/unbound-file`.
    verifiers?: [Symbol | File] # Tests, property tests, benchmarks, or proofs that verify this entity. A symbol resolves in any indexed file (including test files excluded from production ownership, but not files matched by `[ael] ignore`), and a file anchor may name any file in the repository.
    gaps?: [Gap] # Only on a `Requirement`, `Invariant` or `Operation`. May coexist with `verifiers` to describe partial coverage.

    check:
        (gaps and len(gaps) > 0) or (code and len(code) > 0) or (verifiers and len(verifiers) > 0), "impl.Bind must declare at least one non-empty binding field"
