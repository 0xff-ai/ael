#!/usr/bin/env bash
# Gather pre-flight state, commits, merged PRs, and verified issue reporters since the last release tag.
# Usage: .agents/skills/release/scripts/prepare-release.sh
set -euo pipefail

git fetch --tags origin --quiet
branch="$(git rev-parse --abbrev-ref HEAD)"
dirty="$(git status --porcelain)"
prev_tag="$(git tag --list 'v[0-9]*.[0-9]*.[0-9]*' --sort=-v:refname | head -n 1)"
prev_date="$(git log -1 --format=%cI "$prev_tag")"
cargo_ver="$(awk '/^\[workspace\.package\]/{s=1;next}/^\[/{s=0}s&&/^version *=/{gsub(/.*= *"|".*/,"");print;exit}' Cargo.toml)"
behind_ahead="$(git rev-list --left-right --count "origin/main...HEAD" 2>/dev/null || echo "? ?")"

echo "=== PRE-FLIGHT ==="
echo "branch:        $branch"
echo "working_tree:  $([[ -z "$dirty" ]] && echo clean || echo dirty)"
echo "behind_ahead:  $behind_ahead (origin/main...HEAD)"
echo "prev_tag:      $prev_tag ($prev_date)"
echo "cargo_version: $cargo_ver"
echo ""

echo "=== RECENT MAIN CI ==="
gh run list --branch main --limit 5 --json databaseId,status,conclusion,headSha,displayTitle \
  --jq '.[] | "\(.conclusion // .status)\t\(.headSha[0:7])\t\(.displayTitle)"'
echo ""

echo "=== COMMITS SINCE $prev_tag ==="
git log "${prev_tag}..HEAD" --pretty=format:'%h %H %s'
echo -e "\n"

echo "=== MERGED PRS SINCE $prev_tag ==="
gh pr list --state merged --base main --search "merged:>=$prev_date" \
  --json number,title,url,author,mergeCommit \
  --jq '.[] | "#\(.number)\t\(.author.login)\t\(.title)\t\(.url)"'
echo ""

echo "=== REFERENCED ISSUES (VERIFIED REPORTERS) ==="
issues="$(git log "${prev_tag}..HEAD" --format='%B' | grep -oE '(Fixes|Closes|Resolves) #[0-9]+' | grep -oE '[0-9]+' | sort -un || true)"
if [[ -z "$issues" ]]; then
  echo "(none)"
else
  for n in $issues; do
    gh api "repos/0xff-ai/ael/issues/$n" \
      --jq '"#\(.number)\t@\(.user.login)\t\(.title)\t\(.html_url)"'
  done
fi
