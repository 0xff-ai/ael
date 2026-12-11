[package]
name = "ael"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }
packs = { path = ".gen/packs" }

[ael]
packs = ["security"]
ignore = [
    "crates/ael-testkit/**",
    "npm/scripts/test-npm-wrapper.mjs",
    "ui/playwright.config.ts",
    "ui/playwright.pages.config.ts",
    "ui/src/atlas/testing.ts",
    "ui/src/diagrams/testing.ts",
    "ui/src/testing/**",
    "ui/vite.config.ts",
]
