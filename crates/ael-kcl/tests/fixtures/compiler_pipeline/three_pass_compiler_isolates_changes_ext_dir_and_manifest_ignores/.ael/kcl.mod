[package]
name = "kcl_test_fixture"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }

[ael]
ignore = ["legacy/**", "generated/**"]
