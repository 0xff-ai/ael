#!/usr/bin/env bash
# Bump versions, validate parity/spec/tests, and optionally commit, tag, and push a release.
# Usage: .agents/skills/release/scripts/cut-release.sh <semver> [--ship]
set -euo pipefail

ver="${1:-}"
ship="${2:-}"
[[ "$ver" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || {
  echo "usage: $0 <semver> [--ship]" >&2; exit 2
}
[[ -z "$ship" || "$ship" == "--ship" ]] || { echo "unknown flag: $ship" >&2; exit 2; }

# 1. Bump Cargo.toml, npm/ael/package.json, and Cargo.lock
awk -v v="$ver" '
  /^\[workspace\.package\]/ { s=1 }
  /^\[/ && !/^\[workspace\.package\]/ { s=0 }
  s && /^version *= *"/ { sub(/"[^"]*"/, "\"" v "\""); s=0 }
  { print }
' Cargo.toml > Cargo.toml.tmp && mv Cargo.toml.tmp Cargo.toml

jq --arg v "$ver" '
  .version = $v |
  .optionalDependencies |= with_entries(.value = $v)
' npm/ael/package.json > npm/ael/package.json.tmp && mv npm/ael/package.json.tmp npm/ael/package.json

cargo metadata --format-version 1 >/dev/null

# 2. Verify CHANGELOG.md structure and version parity
grep -qE "^## \[${ver//./\\.}\] - [0-9]{4}-[0-9]{2}-[0-9]{2}$" CHANGELOG.md || {
  echo "CHANGELOG.md missing heading: ## [$ver] - YYYY-MM-DD" >&2; exit 1
}
grep -qF "[$ver]: https://github.com/0xff-ai/ael/compare/" CHANGELOG.md || {
  echo "CHANGELOG.md missing compare link for [$ver]" >&2; exit 1
}
grep -qF "[Unreleased]: https://github.com/0xff-ai/ael/compare/v${ver}...HEAD" CHANGELOG.md || {
  echo "CHANGELOG.md [Unreleased] compare link does not start at v$ver" >&2; exit 1
}

# 3. Validate build, wrapper test, and spec gate
cargo check --locked --workspace
node npm/scripts/npm-wrapper.test.mjs 2>/dev/null || node npm/scripts/test-npm-wrapper.mjs
AEL_NO_DAEMON=1 ./scripts/gate.sh --spec-only

echo "==> release validation passed for v$ver"
git status -sb
git diff --stat

if [[ "$ship" == "--ship" ]]; then
  git add CHANGELOG.md Cargo.toml Cargo.lock npm/ael/package.json
  git commit -m "chore(release): cut v${ver}"
  git tag -a "v${ver}" -m "v${ver}"
  git push origin main "v${ver}"
  echo "==> pushed main and v${ver}"
  gh run list --workflow release.yml --limit 3
fi
