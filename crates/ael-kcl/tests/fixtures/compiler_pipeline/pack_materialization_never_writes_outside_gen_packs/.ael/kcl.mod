[package]
name = "pack_boundary"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }
packs = { path = "../external_packs" }

[ael]
packs = ["security"]
