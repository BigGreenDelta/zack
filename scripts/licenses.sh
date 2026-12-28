#!/bin/sh
# Writes THIRD_PARTY_LICENSES.txt: the licences of everything built into the app, the command and the server.
# Stops when a dependency has none, or one that scripts/licenses/about.toml does not list.
set -eu
cd "$(dirname "$0")/.."
version=0.9.3 sum=3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if ! command -v cargo-about >/dev/null; then
  [ "$(uname -sm)" = "Linux x86_64" ] || { echo "Run: cargo install --locked cargo-about@$version" >&2; exit 1; }
  name=cargo-about-$version-x86_64-unknown-linux-musl
  curl -fsSL "https://github.com/EmbarkStudios/cargo-about/releases/download/$version/$name.tar.gz" -o "$tmp/about.tar.gz"
  echo "$sum  $tmp/about.tar.gz" | sha256sum --check --quiet -
  tar -xzf "$tmp/about.tar.gz" -C "$tmp"
  PATH=$tmp/$name:$PATH
fi

cargo-about about generate --workspace --all-features --locked --fail \
  -c scripts/licenses/about.toml scripts/licenses/about.hbs -o "$tmp/crates.txt"
cargo metadata --locked --format-version 1 > "$tmp/metadata.json"

{
  echo "Zack is under the MIT licence, see LICENSE. It contains the work of others, under the licences below."
  echo
  echo "The Rust standard library ($(rustc --version | cut -d ' ' -f 1,2)) is built in as well."
  echo "Copyright (c) The Rust Project Contributors, MIT or Apache-2.0. Both texts are below."
  echo "Its own parts: https://github.com/rust-lang/rust/blob/$(rustc --version | cut -d ' ' -f 2)/COPYRIGHT"
  echo
  echo "The server image also has packages of Debian. Their notices are in the image: /usr/share/doc/*/copyright"
  echo
  cat "$tmp/crates.txt"
  # The app embeds its fonts.
  for font in crates/zack-app/assets/fonts/*.txt; do
    printf '\n%s\nThe font of %s\n%s\n' "================================================================================" \
      "$(basename "$font" .txt)" "--------------------------------------------------------------------------------"
    cat "$font"
  done
  python3 -I scripts/licenses/notices.py "$tmp/crates.txt" < "$tmp/metadata.json"
} > "$tmp/all.txt"
mv "$tmp/all.txt" THIRD_PARTY_LICENSES.txt
wc THIRD_PARTY_LICENSES.txt
