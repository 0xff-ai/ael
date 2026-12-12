---
name: release
description: Interactively draft CHANGELOG.md, bump versions, validate, commit, tag, and push an AEL release. Use when the user invokes /release or asks to cut a new release of AEL.
---

# Release AEL

All mechanical steps live in `.agents/skills/release/scripts/`. Your job is the editorial changelog pass and user confirmation gates.

1. **Gather release data:** Run `.agents/skills/release/scripts/prepare-release.sh`. Stop if `main` is dirty, out of sync with `origin/main`, or failing CI (unless the user overrides).
2. **Draft changelog interactively:** Read the editor notes at the top of `CHANGELOG.md`, propose the next semver version, and draft the new `## [VERSION] - YYYY-MM-DD` section (user-facing outcomes only, Keep a Changelog headings, linked PRs/commits, updated compare links, and verified reporter credits from step 1). Iterate with the user until they approve both version and prose.
3. **Write & validate:** Update `CHANGELOG.md` with the approved entry, then run `.agents/skills/release/scripts/cut-release.sh <VERSION>` to bump `Cargo.toml`, `Cargo.lock`, and `npm/ael/package.json` and run all checks.
4. **Confirm & ship:** Show the resulting `git diff --stat` and ask for explicit confirmation. Only after approval, run `.agents/skills/release/scripts/cut-release.sh <VERSION> --ship` to commit, tag, and push.
5. **Follow-up:** Share the `Release AEL` workflow run URL and remind the user to add the release entry in `ael-site`'s `web/content/releases.json`.
