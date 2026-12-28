[package]
name = "repo"

[dependencies]
ael = { path = ".gen/ael" }

[ael]
ignore = ["legacy/**", "packages/unowned/**"]
