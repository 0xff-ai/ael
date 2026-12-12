---
name: release
description: Interactively draft CHANGELOG.md, bump versions, validate, commit, tag, and push an AEL release. Use when the user invokes /release or asks to cut a new release of AEL.
---

# Release AEL

Cut a new version of AEL end-to-end with an interactive changelog review and strict pre-tag checks.

## Constraints

- Never push `main` or a `v*` tag without explicit confirmation from the user after showing the final diff and version.
- Never fabricate issue reporters or PR numbers. Always verify issue authors via `gh api` (do not rely on `gh issue view`, which can fail on deprecated Projects-classic GraphQL fields).
- Keep `CHANGELOG.md` strictly compatible with both its editor notes and `ael-site`'s `web/scripts/changelog.mjs` parser.
- Run commands with `AEL_NO_DAEMON=1` when invoking `ael` or `./scripts/gate.sh`.

## Step 1: Pre-flight checks

Run these checks first and stop if any fail (unless the user explicitly overrides):

```bash
git status -sb
git fetch --tags origin
git rev-list --left-right --count HEAD...origin/main
PREV_TAG=$(git tag --list 'v[0-9]*.[0-9]*.[0-9]*' --sort=-v:refname | head -n 1)
echo "Previous stable tag: $PREV_TAG"
gh run list --branch main --limit 5
```

Confirm:
1. Current branch is `main`, working tree is clean, and `HEAD` is in sync with `origin/main`.
2. Latest CI run on `main` is green.
3. Current version in `Cargo.toml` (`[workspace.package].version`) and `npm/ael/package.json` matches `PREV_TAG`.

## Step 2: Gather changes since the previous tag

Collect commits, merged PRs, and fixed issues since `$PREV_TAG`:

```bash
git log "${PREV_TAG}..HEAD" --pretty=format:'%h %H %s'
PREV_DATE=$(git log -1 --format=%cI "$PREV_TAG")
gh pr list --state merged --base main --search "merged:>=$PREV_DATE" --json number,title,mergeCommit,author,url
```

For every issue referenced by `Fixes #N` / `Closes #N` in commit messages or PR bodies, verify the actual reporter via REST:

```bash
gh api "repos/0xff-ai/ael/issues/<N>" --jq '{number, title, reporter: .user.login, url: .html_url}'
```

## Step 3: Propose version and draft changelog interactively

1. Read `CHANGELOG.md` (including its top HTML comment editor notes) to match exact tone, wrapping, and link style.
2. Propose the next version (`X.Y.Z` or prerelease) based on the user-facing changes since `$PREV_TAG`.
3. Draft the new `## [X.Y.Z] - YYYY-MM-DD` section following these rules:
   - **Headings:** Use only `### Added`, `### Changed`, `### Deprecated`, `### Removed`, `### Fixed`, `### Security` — omit empty sections.
   - **User-facing:** Describe what users can now do or what now works. Name CLI commands or surfaces (`ael check`, `ael diff`, the Workbench) when helpful; omit crate names, internal refactors, test pruning, and CI upkeep unless there is a visible user effect.
   - **Concise:** One bullet per user-facing change (1–2 lines), folding related commits and PRs together.
   - **Refs:** End each bullet with trailing Markdown links to its PR `([#N](https://github.com/0xff-ai/ael/pull/N))` or commit `([short](https://github.com/0xff-ai/ael/commit/full))` before the final period (or inside the trailing parens, matching existing entries).
   - **Credits:** If external/community-reported issues were fixed, update the closing footnote:
     `*Thanks to [@user](https://github.com/user) for reporting [#N](https://github.com/0xff-ai/ael/issues/N) — the issues behind this release's fixes.*`
   - **Compare links:** Update `[Unreleased]` to compare `vX.Y.Z...HEAD` and add `[X.Y.Z]` comparing `${PREV_TAG}...vX.Y.Z`.
4. **Show the proposed version and full drafted changelog entry to the user.** Iterate until the user explicitly approves the version and prose.

## Step 4: Bump versions and update files

Once the user approves the version (`VERSION`) and changelog text:

1. Update `[workspace.package]` `version` in `Cargo.toml` to `"$VERSION"`.
2. Update `version` and all four entries under `optionalDependencies` in `npm/ael/package.json` to `"$VERSION"`.
3. Refresh `Cargo.lock` so workspace crate versions match `Cargo.toml`:
   ```bash
   cargo metadata --format-version 1 >/dev/null
   ```
4. Write the approved release section, empty `## [Unreleased]` header above it, updated credits (if applicable), and updated compare links into `CHANGELOG.md`.

## Step 5: Validate before committing

Run all of the following checks:

```bash
# 1. Verify version parity across Cargo.toml, npm/ael/package.json, and CHANGELOG.md
python3 - "$VERSION" <<'PY'
import json, re, sys, tomllib
ver = sys.argv[1]
cargo_ver = tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"]
assert cargo_ver == ver, f"Cargo.toml has {cargo_ver}, expected {ver}"
pkg = json.load(open("npm/ael/package.json"))
assert pkg["version"] == ver, f"npm/ael/package.json version is {pkg['version']}"
for dep, dep_ver in pkg["optionalDependencies"].items():
    assert dep_ver == ver, f"{dep} has {dep_ver}, expected {ver}"
cl = open("CHANGELOG.md").read()
assert re.search(rf"^## \[{re.escape(ver)}\] - \d{{4}}-\d{{2}}-\d{{2}}$", cl, re.M), "Missing release heading in CHANGELOG.md"
assert f"[{ver}]: https://github.com/0xff-ai/ael/compare/" in cl, "Missing compare link in CHANGELOG.md"
assert f"[Unreleased]: https://github.com/0xff-ai/ael/compare/v{ver}...HEAD" in cl, "Unreleased compare link not updated"
print(f"Version and CHANGELOG.md checks passed for {ver}")
PY

# 2. Verify locked workspace compilation and npm wrapper test
cargo check --locked --workspace
node npm/scripts/npm-wrapper.test.mjs 2>/dev/null || node npm/scripts/test-npm-wrapper.mjs

# 3. Verify AEL spec check
AEL_NO_DAEMON=1 ./scripts/gate.sh --spec-only
```

## Step 6: Confirm, commit, tag, and push

1. Show `git status -sb` and `git diff --stat` (should touch only `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`, and `npm/ael/package.json`).
2. Ask the user for explicit final confirmation to commit `chore(release): cut v$VERSION`, create tag `v$VERSION`, and push `main` and `v$VERSION` to `origin`.
3. After confirmation:
   ```bash
   git add CHANGELOG.md Cargo.toml Cargo.lock npm/ael/package.json
   git commit -m "chore(release): cut v${VERSION}"
   git tag -a "v${VERSION}" -m "v${VERSION}"
   git push origin main "v${VERSION}"
   ```

## Step 7: Post-push verification

1. Check that `.github/workflows/release.yml` started for `v${VERSION}`:
   ```bash
   gh run list --workflow release.yml --limit 3
   ```
2. Report the GitHub Actions release run URL, expected GitHub Release URL (`https://github.com/0xff-ai/ael/releases/tag/v${VERSION}`), and remind the user to add the new release metadata entry in `ael-site`'s `web/content/releases.json` (headline, hero line, emphasized phrases) once the release workflow finishes.
