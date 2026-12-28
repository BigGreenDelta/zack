#!/bin/sh
# Puts the two pinned files of the search model into a folder. They are data and are
# never executed. Used by the image, by CI and for local tests.
#
#   scripts/search-model.sh <dir>
#
# crates/zack-embed checks the same digests again before it reads the files.
set -eu
dir=$1
from=https://huggingface.co/hindsight-ai/hs-embed-1/resolve/241c31fa81801ed1fedc5370a008b89d8ccba025
mkdir -p "$dir"
cd "$dir"
check() {
  sha256sum -c - <<'SUMS'
ad880bb19889113774d139ca02c20d4eeda936ebefb3e0d647492b20968ce432  model.onnx
f34b44a6dc8a0eef651bfa10e8325057530152606a69d9c3b6ae02efb1558f0a  tokenizer.json
SUMS
}
if [ -f model.onnx ] && [ -f tokenizer.json ] && check >/dev/null 2>&1; then
  exit 0
fi
get() { curl -fsSL --proto '=https' --retry 5 --retry-all-errors --max-time 600 -o "$1" "$2"; }
get model.onnx "$from/onnx/model.onnx"
get tokenizer.json "$from/tokenizer.json"
check
chmod 0444 model.onnx tokenizer.json
