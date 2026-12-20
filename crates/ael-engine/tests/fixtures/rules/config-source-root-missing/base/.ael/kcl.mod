[package]
name = "fixture"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }
packs = { path = ".gen/packs" }

[ael]
[ael.source_roots]
python = ["src/missing"]
