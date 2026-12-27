#!/bin/sh
# Installs the native zack command. Nothing is installed unless the checksum
# list carries a valid signature of the pinned release key.
set -eu

BASE='@BASE@'
KEY='@KEY@'
ORIGIN='@ORIGIN@'
BIN="${ZACK_BIN_DIR:-$HOME/.local/bin}"

fail() { printf 'zack: %s\n' "$1" >&2; exit 1; }

main() {
  [ -n "$BASE" ] && [ -n "$KEY" ] || fail "this server has no signed release yet. See $ORIGIN/setup.md"
  command -v curl >/dev/null 2>&1 || fail 'curl is required'

  case "$(uname -s)" in
    Darwin) os=apple-darwin ;;
    Linux) os=unknown-linux-gnu ;;
    *) fail "no build for $(uname -s). See $ORIGIN/download" ;;
  esac
  case "$(uname -m)" in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "no build for $(uname -m). See $ORIGIN/download" ;;
  esac
  [ "$arch-$os" != aarch64-unknown-linux-gnu ] || fail "no build for Linux on ARM64 yet. See $ORIGIN/setup.md"
  file="zack-$arch-$os"

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 1' HUP INT TERM
  for name in SHA256SUMS SHA256SUMS.sig "$file"; do
    curl --proto '=https' --tlsv1.2 -fsSL "$BASE/$name" -o "$tmp/$name" || fail "could not download $name"
  done

  printf '%s\n' "$KEY" >"$tmp/key.pem"
  verified=
  for ssl in openssl /opt/homebrew/opt/openssl@3/bin/openssl /usr/local/opt/openssl@3/bin/openssl; do
    command -v "$ssl" >/dev/null 2>&1 || continue
    if "$ssl" pkeyutl -verify -pubin -inkey "$tmp/key.pem" -rawin \
      -in "$tmp/SHA256SUMS" -sigfile "$tmp/SHA256SUMS.sig" >/dev/null 2>&1; then
      verified=1
      break
    fi
  done
  [ -n "$verified" ] || fail 'the release signature could not be verified. This needs OpenSSL 3 (macOS: brew install openssl@3)'

  want=$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1; exit }' "$tmp/SHA256SUMS")
  if command -v sha256sum >/dev/null 2>&1; then
    got=$(sha256sum "$tmp/$file")
  else
    got=$(shasum -a 256 "$tmp/$file")
  fi
  [ -n "$want" ] && [ "$want" = "${got%% *}" ] || fail 'the download does not match its checksum'

  mkdir -p "$BIN"
  chmod 755 "$tmp/$file"
  # A rename in the same directory never leaves a half-written command.
  cp "$tmp/$file" "$BIN/.zack.$$"
  mv -f "$BIN/.zack.$$" "$BIN/zack"
  printf 'Installed %s\n' "$BIN/zack"
  case ":$PATH:" in
    *":$BIN:"*) ;;
    *) printf 'Add %s to your PATH.\n' "$BIN" ;;
  esac
  printf 'Next: zack connect --url %s\n' "$ORIGIN"
}

main
