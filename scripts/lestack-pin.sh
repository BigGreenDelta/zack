#!/usr/bin/env bash
# Writes the list of LeStack files that `zack lestack on` fetches: the commit, then one digest and
# path per file. Zack takes a file only if it has exactly this digest.
#
#   scripts/lestack-pin.sh <checkout of github.com/duozokker/lestack> [commit]
set -euo pipefail
repo=${1:?the checkout of lestack}
commit=$(git -C "$repo" rev-parse "${2:-origin/main}^{commit}")
out=$(cd "$(dirname "$0")/.." && pwd)/crates/zack-cli/assets/lestack.txt
{
  echo "$commit"
  git -C "$repo" ls-tree -r --name-only "$commit" -- skills | LC_ALL=C sort | while read -r path; do
    printf '%s %s\n' "$(git -C "$repo" show "$commit:$path" | sha256sum | cut -d' ' -f1)" "$path"
  done
} > "$out"
echo "$(($(wc -l < "$out") - 1)) files of $commit"
