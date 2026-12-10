[package]
name = "ael3_self"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }
packs = { path = ".gen/packs" }

[ael]
ignore = ["crates/ael-testkit/**", "ui/**", "npm/**"]
