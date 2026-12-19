use crate::render::code_list;

pub(super) fn render() -> String {
    let data = ael_engine::manifest();
    let manifest = data.example;
    let excluded_dirs = code_list(data.excluded_dirs.iter().map(|dir| format!("{dir}/")));
    let production_ignores = code_list(data.production_ignores);
    let auto_ignores = code_list(data.auto_ignore_dirs.iter().map(|dir| format!("{dir}/**")));
    format!(
        r#"# AEL manifest (`.ael/kcl.mod`)

`.ael/kcl.mod` configures the KCL package, generated dependencies, optional packs, production ignore globs, and import search directories. `ael init` creates it.

```toml
{manifest}```

- `[package]`: KCL package metadata. `ael init` infers `name` from `Cargo.toml`, `package.json`, `go.mod`, `pyproject.toml`, or the directory name.
- `[dependencies]`: Generated ontology in `.ael/.gen/` (gitignored; materialized by `ael init` and `ael check`).
- `[ael] packs`: Optional packs. `"security"` enables `import packs.security as security` and `security.Label(...)`. An unknown pack name fails compilation, and the error lists the packs that exist.
- `[ael] experimental` enables opt-in language adapters. For example, set `experimental = ["lang:solidity"]` under `[ael]` to index Solidity and Foundry projects. Run `ael features` to see the available identifiers, maturity levels and active settings.
- `[ael] track_assets` accepts repository-relative globs such as `["**/*.sql", "**/*.svelte", "Dockerfile"]`. Matching files participate in component ownership checks in `check`, `vet`, and `diff` without requiring a parser. `ignore` takes precedence.
- `[ael] ignore`: Repo-relative globs skip production ownership checks (`bind/unowned-file`) and drift indexing. Matching test files stay indexed for `impl.Bind.verified_by`. Excluded directories below are never indexed.

## Ordered source roots

Use `[ael.source_roots]` to tell AEL where to look for Python modules and C headers across the repository.

```toml
[ael.source_roots]
python = ["src_root"]
c = ["include", "third_party/foo/include"]
```

The first match wins. Use repository-relative directories with `/` separators and `.` for the repository root. Empty lists keep the defaults. Empty paths, absolute paths, `..` segments, globs and duplicate directories after normalization are errors. Only enabled Python and C resolvers accept roots. A missing directory produces a warning.

- Python relative imports stay relative to the importing file. Absolute imports search the configured roots, the importer's own project and its `src`, the repository root and its `src`, then a unique other project providing the package. Packages take precedence over modules. A suffix match can suggest a root without creating a dependency.
- C quoted includes search the including directory, configured roots, then `include`, `src` and `.`. Angle brackets search only configured roots before classifying a header as external. AEL never searches host headers.

`ael check` warns when a configured root shadows a declared external package or header. Adding, removing or reordering roots can redirect unchanged imports, so `ael diff` reports these edits as breaking configuration changes. Source roots leave symbol names and pins unchanged.

## Ignored by default

These directories are never indexed, at any depth: {excluded_dirs}.

These globs are left out of production ownership but stay indexed repo-wide for verifier symbols in `impl.Bind.verified_by`: {production_ignores}.

## Globs & barrel files

- `ignore` and `owns` globs use repo-relative paths with `/` separators, even on Windows. Omit leading `./` or `/`.
- `*` matches within one path segment (`src/*.rs` is non-recursive); `**` matches any depth. An `owns` glob matching zero files fails `bind/broken-anchor`.
- Put vendored, fixture, or generated directories in `[ael] ignore`. `ael init` adds each of these directories wherever it appears: {auto_ignores}. It also adds TypeScript `.d.ts` files and Vite, Vitest and ESLint config files. Keep pure re-export barrels (`src/lib.rs`, `mod.rs`, `index.ts`, `__init__.py`) and C umbrella headers owned when possible. Ignored pure barrels and headers still route imports for verification. See `ael doc languages` for language-specific routing.
"#
    )
}
