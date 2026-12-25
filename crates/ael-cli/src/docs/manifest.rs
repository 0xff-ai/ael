use crate::render::code_list;

pub(super) fn render() -> String {
    let data = ael_engine::manifest();
    let manifest = data.example.as_str();
    let excluded_dirs = code_list(data.excluded_dirs.iter().map(|dir| format!("{dir}/")));
    let auto_ignores = code_list(data.auto_ignore_dirs.iter().map(|dir| format!("{dir}/**")));
    let root_names: Vec<_> = data
        .source_root_languages()
        .map(|lang| lang.display_name)
        .collect();
    let root_example: String = data
        .source_root_languages()
        .map(|lang| format!("{} = [\"include\"]\n", lang.id))
        .collect();
    let auto_ignore_langs: Vec<_> = data
        .auto_ignore_languages()
        .map(|lang| lang.display_name)
        .collect();
    let barrels = code_list(data.barrel_entries());
    format!(
        r#"# AEL manifest (`.ael/kcl.mod`)

`.ael/kcl.mod` configures the KCL package, generated dependencies, optional packs, production ignore globs, and import search directories. `ael init` creates it.

```toml
{manifest}```

- `[package]`: KCL package metadata. `ael init` infers `name` from the root project manifest discovered by an enabled language pack, or from the directory name.
- `[dependencies]`: Generated ontology in `.ael/.gen/` (gitignored; materialized by `ael init` and `ael check`).
- `[ael] packs`: Optional packs. `"security"` enables `import packs.security as security` and `security.Label(...)`. An unknown pack name fails compilation, and the error lists the packs that exist.
- `[ael] experimental` enables opt-in language adapters when built into the binary. Run `ael features` to see the available identifiers, maturity levels and active settings.
- `[ael] track_assets` accepts repository-relative globs such as `["**/*.sql", "**/*.svelte", "Dockerfile"]`. Matching files participate in component ownership checks in `check`, `vet`, and `diff` without requiring a parser. `ignore` takes precedence.
- `[ael] signature_policy`: `"exact"` (default) fails on any anchored signature change; `"compatible"` lowers backwards-compatible signature changes to warnings while breaking, needs-review, and unclassified changes still fail.
- `[ael] ignore`: Repo-relative globs exclude matching paths from source indexing, manifest discovery, ownership checks (`bind/unbound-file`), and drift indexing (including matching test files and manifests). Excluded directories below are never indexed.

## Ordered source roots

Use `[ael.source_roots]` to configure import search directories for packs that accept them ({}).

```toml
[ael.source_roots]
{root_example}```

The first match wins. Use repository-relative directories with `/` separators and `.` for the repository root. Empty lists keep the defaults. Empty paths, absolute paths, `..` segments, globs and duplicate directories after normalization are errors. A missing directory produces a warning.

`ael check` warns when a configured root shadows a declared external dependency. Adding, removing or reordering roots can redirect unchanged imports, so `ael diff` reports these edits as breaking configuration changes. Source roots leave symbol names and pins unchanged. See `ael doc languages` for each language's search order.

## Ignored by default

These directories are never indexed, at any depth: {excluded_dirs}.

Each enabled language pack classifies files into three roles: production source, tests (including benchmarks such as `*_test.go`, `*.test.ts`, `*.t.sol`, and Cargo crate-root `tests/` or `benches/` targets), and irrelevant non-production files (such as Cargo `examples/`, TypeScript `*.stories.*` and tool configs, or Foundry `script/`). Tests stay indexed for verifier symbols in `impl.Bind.verifiers` but are exempt from ownership and drift; irrelevant files are not indexed and are neither owned production code nor test/verifier candidates.

## Globs & barrel files

- `ignore` and `code` globs use repo-relative paths with `/` separators, even on Windows. Omit leading `./` or `/`.
- `*` matches within one path segment (`src/*.ext` is non-recursive); `**` matches any depth. A `code` glob matching zero files fails `bind/broken-anchor`.
- Put vendored, fixture, or generated directories in `[ael] ignore`. `ael init` adds each of these directories wherever it appears: {auto_ignores}. Enabled packs that contribute file or tool-config auto-ignores: {}. Keep pure re-export barrels and umbrella headers ({barrels}) owned rather than ignored, because excluded files are not indexed and cannot route imports for verification. See `ael doc languages` for language-specific routing.
"#,
        root_names.join(", "),
        auto_ignore_langs.join(", "),
    )
}
