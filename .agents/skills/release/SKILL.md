---
name: release
description: Interactively draft CHANGELOG.md, bump versions, validate, commit, tag, and push an AEL release. Use when the user invokes /release or asks to cut a new release of AEL.
---

# Release AEL

Cut a new version of AEL end-to-end with an interactive changelog review and strict pre-tag checks. All mechanical steps live in `scripts/release.ts`.

## Constraints

- Never pass `--ship` (which commits, tags, and pushes `main` + `v*`) without explicit confirmation from the user after showing the final diff and version.
- Never fabricate issue reporters or PR numbers; rely on the REST-verified output of `mise run release:prepare`.
- Keep `CHANGELOG.md` strictly compatible with its top editor notes and `ael-site`'s `web/scripts/changelog.mjs` parser.

## Workflow

1. **Pre-flight & gather changes:** Run `mise run release:prepare`. Stop if branch is not `main`, tree is dirty, `HEAD` is out of sync with `origin/main`, or latest CI is red (unless the user explicitly overrides).
2. **Draft changelog interactively:** Read `CHANGELOG.md` (including its top HTML comment rules), propose the next semver version, and draft `## [X.Y.Z] - YYYY-MM-DD` (user-facing bullets only, valid Keep a Changelog headings, trailing PR/commit links, community credits if applicable, updated `[Unreleased]` and `[X.Y.Z]` compare links). Iterate until the user explicitly approves the version and prose.
3. **Bump & update changelog:** Run `mise run release:cut -- <VERSION> --bump-only` to bump `Cargo.toml`, `Cargo.lock`, and `npm/ael/package.json`, then write the approved section and compare links into `CHANGELOG.md`.
4. **Validate:** Run `mise run release:cut -- <VERSION>` (verifies version parity, `CHANGELOG.md` headings/links, `cargo check --locked --workspace`, npm wrapper test, and `scripts/gate.ts --spec-only`).
5. **Confirm & ship:** Show `git status -sb` and `git diff --stat` (must touch only `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`, `npm/ael/package.json`). Ask for explicit confirmation, then run `mise run release:cut -- <VERSION> --ship`.
6. **Post-push:** Check `gh run list --workflow release.yml --limit 3`, report the workflow and expected GitHub Release URLs, and remind the user to add the release metadata entry in `ael-site`'s `web/content/releases.json`.
