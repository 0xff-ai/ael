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

1. **Pre-flight & gather changes:** Run `mise run release:prepare`. Stop if branch is not `main`, tree is dirty, `HEAD` is out of sync with `origin/main`, or latest CI is red (unless the user explicitly overrides). CI does not test macOS, so also run `gh workflow run cli-tests.yml --ref main`, which tests every platform, and wait for it to pass. The release workflow repeats these tests and publishes nothing if they fail.
2. **Review notes and version.** Use the previous stable tag as the comparison base. Review user-facing changes, links, and credits under `[Unreleased]` with the user.
   - For a release candidate such as `0.3.0-rc.1`, commit any notes updates separately. Leave the heading and compare links unchanged.
   - For a stable release, propose a dated `## [X.Y.Z] - YYYY-MM-DD` section. Wait for approval of the version and prose before updating the heading and both compare links.
3. **Bump and validate.** Run `mise run release:cut -- <VERSION>` with the full version, including any prerelease suffix, without a leading v. This updates Cargo.toml, Cargo.lock, npm/ael/package.json and npm/pi-ael/package.json, then checks version parity, the changelog, the workspace build, the npm wrapper, the spec and pins.
4. **Confirm and ship.** Show the version, `git status -sb`, and `git diff --stat`. Expect only the four version files plus CHANGELOG.md for stable releases. After explicit confirmation, run `mise run release:cut -- <VERSION> --ship`.
5. **Verify publication.** Check `gh run list --workflow release.yml --limit 3` and report the workflow and GitHub Release URLs. Tag pushes skip npm publishing. To publish to npm, wait for the GitHub Release, then run `gh workflow run release.yml --ref "$TAG" -f publish_npm=true`. That run verifies the release's binaries and packages them for npm. It builds nothing and leaves the release unchanged.
   - Download the release into an empty directory with `gh release download "$TAG" -R 0xff-ai/ael`. Check the five platform archives and WASM with `sha256sum -c SHA256SUMS`. Run `gh attestation verify "$file" -R 0xff-ai/ael` for each archive and the WASM.
   - Verify `sign-macos` succeeded in the `release` environment (Developer ID Application signature and Apple notarization `Accepted` for both macOS targets).
   - Use `docker buildx imagetools inspect` to confirm `ghcr.io/0xff-ai/ael:${TAG#v}` includes linux/amd64 and linux/arm64 and matches the channel digest. Verify with `gh attestation verify "oci://ghcr.io/0xff-ai/ael:${TAG#v}" -R 0xff-ai/ael --bundle-from-oci`.
   - Candidates are GitHub prereleases and use `next`. Verify `latest` remains unchanged. Skip Homebrew and website announcements.
   - Stable releases use `latest` and include the Homebrew formula. Remind the user to update `ael-site`'s `web/content/releases.json`.
