[package]
name = "agentic_engineering_language"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }
packs = { path = ".gen/packs" }

[ael]
# Repository-relative globs excluded from source indexing.
ignore = ["ui/src/ael/schema.generated.ts", "crates/ael-testkit/fixtures/**", "crates/*/tests/fixtures/**"]
