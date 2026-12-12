#!/usr/bin/env bash
# Run scripts/gate.sh on the working tree as a throwaway commit.
#
#   scripts/gate-worktree.sh [--base REV] [-- <gate.sh args>]
#
# Why: the UI live-contract suites compile the real .ael/ through `ael serve`,
# which fails with model/readonly-spec while .ael/ edits are uncommitted, and a
# target/ shared between worktrees mixes paths into artifacts.
#
# What: creates a detached worktree at HEAD, applies the tracked diff (staged
# and unstaged, binary-safe), copies untracked non-ignored files, commits them
# as a throwaway commit, and runs scripts/gate.sh there with AEL_BASE set from
# --base, else from the merge base gate.sh resolves by default (computed
# against this checkout's HEAD, before the snapshot commit).
#
# Builds use target/gate-worktree/ under this checkout, linked into the
# throwaway worktree, so they stay warm but never share target/. Concurrent runs
# against the same checkout are not supported.
#
# The worktree is removed on exit, including on failure or interrupt. The
# gate's exit status is propagated.
set -euo pipefail

usage() {
  echo "usage: scripts/gate-worktree.sh [--base REV] [-- <gate.sh args>]" >&2
}

BASE_REV=""
GATE_ARGS=()
while (($#)); do
  case "$1" in
    --base)
      if [[ $# -lt 2 ]]; then usage; exit 2; fi
      BASE_REV="$2"
      shift 2
      ;;
    --)
      shift
      GATE_ARGS=("$@")
      break
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "unknown option: $1 (gate.sh args go after --)" >&2
      usage
      exit 2
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SRC="$(git -C "$SCRIPT_DIR" rev-parse --show-toplevel)"
TARGET_DIR="$SRC/target/gate-worktree"
TMP_ROOT="${TMPDIR:-/tmp}"
TMP_ROOT="${TMP_ROOT%/}"
# Deterministic per checkout: a stable CARGO_MANIFEST_DIR keeps builds warm.
WT="$TMP_ROOT/ael-gate-worktree-$(printf '%s' "$SRC" | cksum | cut -d' ' -f1)"

WT_CREATED=0
PATCH=""
# shellcheck disable=SC2317 # invoked by the EXIT trap below
cleanup() {
  local status=$?
  trap - EXIT
  if [[ "$WT_CREATED" -eq 1 ]]; then
    if [[ -L "$WT/target" ]]; then rm -f "$WT/target"; fi
    git -C "$SRC" worktree remove --force "$WT" >/dev/null 2>&1 || rm -rf "$WT"
    git -C "$SRC" worktree prune >/dev/null 2>&1 || true
  fi
  if [[ -n "$PATCH" ]]; then rm -f "$PATCH"; fi
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Remove a leftover worktree from an interrupted run with the same path.
if [[ -e "$WT" || -L "$WT" ]]; then
  if [[ -L "$WT/target" ]]; then rm -f "$WT/target"; fi
  git -C "$SRC" worktree remove --force "$WT" >/dev/null 2>&1 || rm -rf "$WT"
fi
git -C "$SRC" worktree prune

resolve_default_base() {
  local candidate mb
  for candidate in upstream/main origin/main main; do
    if git -C "$SRC" rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null &&
      mb="$(git -C "$SRC" merge-base HEAD "$candidate" 2>/dev/null)" && [[ -n "$mb" ]]; then
      printf '%s\n' "$mb"
      return 0
    fi
  done
  return 1
}

if [[ -n "$BASE_REV" ]]; then
  if ! BASE_SHA="$(git -C "$SRC" rev-parse --verify --quiet "${BASE_REV}^{commit}")"; then
    echo "unknown --base revision: $BASE_REV" >&2
    exit 2
  fi
  echo "==> base: $BASE_SHA (--base $BASE_REV)"
else
  BASE_SHA="$(resolve_default_base || true)"
  if [[ -n "$BASE_SHA" ]]; then
    echo "==> base: $BASE_SHA (merge-base default)"
  else
    echo "==> base: none resolved; gate.sh will check against HEAD"
  fi
fi

mkdir -p "$TARGET_DIR"
git -C "$SRC" worktree add --quiet --detach "$WT" HEAD
WT_CREATED=1

echo "==> snapshot working tree as a throwaway commit in $WT"
PATCH="$(mktemp "$TMP_ROOT/ael-gate-worktree-patch.XXXXXX")"
git -C "$SRC" diff --binary HEAD > "$PATCH"
if [[ -s "$PATCH" ]]; then
  git -C "$WT" apply --whitespace=nowarn "$PATCH"
fi
while IFS= read -r -d '' untracked; do
  mkdir -p "$WT/$(dirname "$untracked")"
  cp -a "$SRC/$untracked" "$WT/$untracked"
done < <(git -C "$SRC" ls-files --others --exclude-standard -z)
git -C "$WT" add -A
git -C "$WT" \
  -c user.name=ael-gate-worktree -c user.email=gate-worktree@localhost -c commit.gpgsign=false \
  commit --quiet --allow-empty --no-verify -m "gate-worktree: working tree snapshot"

ln -s "$TARGET_DIR" "$WT/target"

GATE_UI_INSTALL=1
for arg in ${GATE_ARGS[@]+"${GATE_ARGS[@]}"}; do
  if [[ "$arg" == "--spec-only" ]]; then GATE_UI_INSTALL=0; fi
done
if [[ "$GATE_UI_INSTALL" -eq 1 && ! -d "$WT/ui/node_modules" ]]; then
  echo "==> install ui dependencies (frozen lockfile)"
  pnpm --dir "$WT/ui" --config.pm-on-fail=ignore install --frozen-lockfile
fi

echo "==> build ael binary"
(cd "$WT" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --bin ael)

echo "==> scripts/gate.sh ${GATE_ARGS[*]-}"
status=0
(
  cd "$WT"
  CARGO_TARGET_DIR="$TARGET_DIR" AEL_BASE="$BASE_SHA" ./scripts/gate.sh ${GATE_ARGS[@]+"${GATE_ARGS[@]}"}
) || status=$?

exit "$status"
