[package]
name = "ael"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }
packs = { path = ".gen/packs" }

[ael]
packs = ["security", "work"]
ignore = [
    "crates/ael-testkit/**",
    "ui/playwright.config.ts",
    "ui/playwright.pages.config.ts",
    "ui/src/atlas/testing.ts",
    "ui/src/diagrams/testing.ts",
    "ui/src/testing/**",
    "ui/vite.config.ts",
]
