#!/usr/bin/env bash
# Check out each upstream pinned in ui/scripts/showcase-registry.json and copy in its spec from
# 0xff-ai/ael-examples at the registry's specSha.
set -euo pipefail

dest=${1:?usage: hydrate-pages-demo.sh <destination>}
registry="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)/showcase-registry.json"

fetch() {
  local root=$1 repository=$2 rev=$3
  git -C "$root" init --quiet
  git -C "$root" fetch --quiet --depth=1 "https://github.com/$repository.git" "$rev"
  git -C "$root" checkout --quiet --detach FETCH_HEAD
}

mkdir -p "$dest"
specs=$(mktemp -d)
trap 'rm -rf "$specs"' EXIT
fetch "$specs" 0xff-ai/ael-examples "$(node -p "require(process.argv[1]).specSha" "$registry")"

node -e '
for (const [repository, { upstreamSha, overlay, showcaseId }] of Object.entries(require(process.argv[1]).upstreams))
  console.log(showcaseId, repository, upstreamSha, overlay.subdirectory);
' "$registry" | while read -r id repository rev spec; do
  mkdir "$dest/$id"
  fetch "$dest/$id" "$repository" "$rev"
  cp -R "$specs/$spec" "$dest/$id/.ael"
  if [[ -f "$dest/$id/.ael/ael.lock" && ! -f "$dest/$id/.ael/ael.pins" ]]; then
    mv "$dest/$id/.ael/ael.lock" "$dest/$id/.ael/ael.pins"
  fi
done
