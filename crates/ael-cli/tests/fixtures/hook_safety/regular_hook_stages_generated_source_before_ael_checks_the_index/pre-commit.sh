#!/bin/sh -e
cat generated.txt > src/caller/index.ts
git add src/caller/index.ts
test ! -f fail-hook
echo generator-succeeded >&2
exit 0