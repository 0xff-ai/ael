#!/usr/bin/env bash
#MISE description="Run the merge gate on uncommitted work as a throwaway commit (gate.sh args go after --)"
#MISE env={AEL_NO_DAEMON = "1"}
#USAGE flag "--base <rev>" help="Base revision for the semantic diff (default: merge-base with main)"
#USAGE arg "[gate-args]..." help="Arguments for scripts/gate.sh, e.g. -- --no-e2e"
# Run scripts/gate.sh on the working tree as a throwaway commit in a detached worktree.
# Usage: scripts/gate-worktree.sh [--base REV] [-- <gate.sh args>]
set -euo pipefail

usage() { echo "usage: scripts/gate-worktree.sh [--base REV] [-- <gate.sh args>]" >&2; }

BASE_REV=""
GATE_ARGS=()
while (($#)); do
  case "$1" in
    --base) [[ $# -ge 2 ]] || { usage; exit 2; }; BASE_REV="$2"; shift 2 ;;
    --) shift; GATE_ARGS=("$@"); break ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown option: $1 (gate.sh args go after --)" >&2; usage; exit 2 ;;
  esac
done

SRC="$(git -C "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)" rev-parse --show-toplevel)"
TARGET_DIR="$SRC/target/gate-worktree"
TMP_ROOT="${TMPDIR:-/tmp}"; TMP_ROOT="${TMP_ROOT%/}"
WT="$TMP_ROOT/ael-gate-worktree-$(printf '%s' "$SRC" | cksum | cut -d' ' -f1)"

WT_CREATED=0
PATCH=""
remove_worktree() {
  [[ -L "$WT/target" ]] && rm -f "$WT/target"
  git -C "$SRC" worktree remove --force "$WT" >/dev/null 2>&1 || rm -rf "$WT"
  git -C "$SRC" worktree prune >/dev/null 2>&1 || true
}
# shellcheck disable=SC2317,SC2329 # invoked by EXIT trap (SC2329 in shellcheck 0.12+)
cleanup() {
  local status=$?
  trap - EXIT
  [[ "$WT_CREATED" -eq 1 ]] && remove_worktree
  [[ -n "$PATCH" ]] && rm -f "$PATCH"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

[[ -e "$WT" || -L "$WT" ]] && remove_worktree
git -C "$SRC" worktree prune

BASE_SHA=""
if [[ -n "$BASE_REV" ]]; then
  BASE_SHA="$(git -C "$SRC" rev-parse --verify --quiet "${BASE_REV}^{commit}")" || {
    echo "unknown --base revision: $BASE_REV" >&2; exit 2
  }
  echo "==> base: $BASE_SHA (--base $BASE_REV)"
else
  for candidate in upstream/main origin/main main; do
    if git -C "$SRC" rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null &&
      BASE_SHA="$(git -C "$SRC" merge-base HEAD "$candidate" 2>/dev/null)" && [[ -n "$BASE_SHA" ]]; then
      echo "==> base: $BASE_SHA (merge-base default)"
      break
    fi
  done
  [[ -z "$BASE_SHA" ]] && echo "==> base: none resolved; gate.sh will check against HEAD"
fi

mkdir -p "$TARGET_DIR"
git -C "$SRC" worktree add --quiet --detach "$WT" HEAD
WT_CREATED=1

echo "==> snapshot working tree as a throwaway commit in $WT"
PATCH="$(mktemp "$TMP_ROOT/ael-gate-worktree-patch.XXXXXX")"
git -C "$SRC" diff --binary HEAD > "$PATCH"
[[ -s "$PATCH" ]] && git -C "$WT" apply --whitespace=nowarn "$PATCH"
while IFS= read -r -d '' untracked; do
  mkdir -p "$WT/$(dirname "$untracked")"
  cp -a "$SRC/$untracked" "$WT/$untracked"
done < <(git -C "$SRC" ls-files --others --exclude-standard -z)
git -C "$WT" add -A
git -C "$WT" \
  -c user.name=ael-gate-worktree -c user.email=gate-worktree@localhost -c commit.gpgsign=false \
  commit --quiet --allow-empty --no-verify -m "gate-worktree: working tree snapshot"
ln -s "$TARGET_DIR" "$WT/target"

if [[ " ${GATE_ARGS[*]-} " != *" --spec-only "* && ! -d "$WT/ui/node_modules" ]]; then
  echo "==> install ui dependencies (frozen lockfile)"
  bun install --cwd "$WT/ui" --frozen-lockfile
fi

if [[ " ${GATE_ARGS[*]-} " == *" --spec-only "* ]]; then
  echo "==> build ael binary"
  (cd "$WT" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --bin ael)
fi

echo "==> scripts/gate.sh ${GATE_ARGS[*]-}"
status=0
(cd "$WT" && CARGO_TARGET_DIR="$TARGET_DIR" AEL_BASE="$BASE_SHA" ./scripts/gate.sh ${GATE_ARGS[@]+"${GATE_ARGS[@]}"}) || status=$?
exit "$status"
