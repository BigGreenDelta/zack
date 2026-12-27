#!/bin/sh
# Installs Zack for this user and signs in. Running it again updates in place.
#   curl -fsSL @ORIGIN@/install.sh | sh
#   curl -fsSL @ORIGIN@/install.sh | sh -s -- --uninstall
# Nothing is installed unless the checksum list carries a valid signature of the pinned key.
set -eu

BASE='@BASE@'
KEY='@KEY@'
SSH_KEY='@SSH_KEY@'
ORIGIN='@ORIGIN@'
ID=io.github.duozokker.zack
BIN="${ZACK_BIN_DIR:-$HOME/.local/bin}"
APPS="${ZACK_APPS_DIR:-/Applications}"
MARK='# added by the Zack installer'

say() { printf '%s\n' "$1"; }
fail() { printf 'zack: %s\n' "$1" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

platform() {
  case "$(uname -s)" in
    Darwin) os=apple-darwin ;;
    Linux) os=unknown-linux-gnu ;;
    *) fail "this command is for Mac and Linux. Get Zack for Windows at $ORIGIN/download" ;;
  esac
  arch=$(uname -m)
  # A terminal under Rosetta calls an Apple silicon Mac x86_64.
  if [ "$os" = apple-darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || :)" = 1 ]; then arch=arm64; fi
  case "$arch" in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "there is no build for $arch yet. See $ORIGIN/download" ;;
  esac
  # A person sits at this computer, so the app makes sense.
  screen=
  if [ -z "${SSH_CONNECTION:-}${SSH_TTY:-}" ]; then
    if [ "$os" = apple-darwin ] || [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then screen=1; fi
  fi
  root="${ZACK_HOME:-${XDG_CONFIG_HOME:-$HOME/.config}/zack}"
  if [ "$os" = apple-darwin ]; then
    profile="$HOME/.zprofile" data="$HOME/Library/Application Support/zack-app"
  else
    profile="$HOME/.profile" data="${XDG_DATA_HOME:-$HOME/.local/share}/zack-app"
  fi
}

fetch() {
  curl --proto '=https' --tlsv1.2 -fsSL "$BASE/$1" -o "$tmp/$1" 2>/dev/null
}
signed() {
  printf '%s\n' "$KEY" >"$tmp/key.pem"
  for ssl in openssl /opt/homebrew/opt/openssl@3/bin/openssl /usr/local/opt/openssl@3/bin/openssl; do
    have "$ssl" || continue
    if "$ssl" pkeyutl -verify -pubin -inkey "$tmp/key.pem" -rawin \
      -in "$tmp/SHA256SUMS" -sigfile "$tmp/SHA256SUMS.sig" >/dev/null 2>&1; then return 0; fi
  done
  # A Mac comes without OpenSSL 3, but with ssh-keygen. The same key signed this file too.
  [ -n "$SSH_KEY" ] && have ssh-keygen && fetch SHA256SUMS.sshsig || return 1
  printf 'zack %s\n' "$SSH_KEY" >"$tmp/signers"
  ssh-keygen -Y verify -f "$tmp/signers" -I zack -n file -s "$tmp/SHA256SUMS.sshsig" \
    <"$tmp/SHA256SUMS" >/dev/null 2>&1
}
download() {
  for name in SHA256SUMS SHA256SUMS.sig "$1"; do
    fetch "$name" || fail "$name could not be downloaded. Check your connection, then run this again"
  done
  signed || fail 'the signature of this release could not be verified, so nothing was installed'
  want=$(awk -v f="$1" '$2 == f || $2 == "*" f { print $1; exit }' "$tmp/SHA256SUMS")
  if have sha256sum; then got=$(sha256sum "$tmp/$1"); else got=$(shasum -a 256 "$tmp/$1"); fi
  [ -n "$want" ] && [ "$want" = "${got%% *}" ] || fail 'the download is damaged, so nothing was installed. Run this again'
}

# Before anything is in its place, so that an install is whole or not there.
check_bin() {
  mkdir -p "$BIN" 2>/dev/null && [ -w "$BIN" ] || fail "$BIN cannot be written, so nothing was installed"
}
# A rename in the same folder never leaves a half-written command.
place_command() {
  rm -rf "$BIN/.zack.$$"
  if [ "$2" = link ]; then ln -s "$1" "$BIN/.zack.$$"; else
    cp "$1" "$BIN/.zack.$$"
    chmod 755 "$BIN/.zack.$$"
  fi
  mv -f "$BIN/.zack.$$" "$BIN/zack"
}
on_path() {
  case ":$PATH:" in *":$BIN:"*) return 0 ;; esac
  if ! grep -qsF "$MARK" "$profile"; then
    if ! { printf '\nexport PATH="%s:$PATH" %s\n' "$BIN" "$MARK" >>"$profile"; } 2>/dev/null; then
      say "$profile cannot be written, so it stays as it is. The command is $BIN/zack"
      return 0
    fi
  fi
  say "New terminals know the zack command. In this one it is $BIN/zack"
}

# Two installs at once would put one app inside the other. The lock is a link that names its
# process, so it exists with its owner or not at all.
busy() { fail 'another install is running. Wait until it is done, then run this again'; }
take_lock() {
  lock="$APPS/.zack-install.lock"
  if ln -sn "$$" "$lock" 2>/dev/null; then held=$lock; return 0; fi
  owner=$(readlink "$lock" 2>/dev/null || :)
  if [ -n "$owner" ]; then
    # An install has the lock for seconds. After half an hour the number belongs to something else.
    if ps -p "$owner" >/dev/null 2>&1 && [ -z "$(find "$lock" -prune -mmin +30 2>/dev/null)" ]; then busy; fi
    # Its process is gone. Only one of several waiting installs can move it away.
    mv "$lock" "$APPS/.zack-stale.$$" 2>/dev/null || busy
    now=$(readlink "$APPS/.zack-stale.$$" || :)
    rm -f "$APPS/.zack-stale.$$"
    if [ "$now" != "$owner" ]; then
      ln -sn "$now" "$lock" 2>/dev/null || :
      busy
    fi
  fi
  ln -sn "$$" "$lock" 2>/dev/null || busy
  held=$lock
  if [ -n "$owner" ]; then put_back "$APPS/.zack-new.$owner"; fi
}
drop_lock() {
  if [ -n "$held" ] && [ "$(readlink "$held" 2>/dev/null || :)" = "$$" ]; then rm -f "$held"; fi
  held=
}
# Ends an unfinished swap. The earlier app is there again, or its folder stays.
put_back() {
  if [ -e "$1/old.app" ] && [ ! -e "$app" ]; then mv "$1/old.app" "$app" || return 0; fi
  rm -rf "$1" 2>/dev/null || :
}
cleanup() {
  if [ -n "$new" ]; then put_back "$new"; fi
  drop_lock
  rm -rf "$tmp"
}

install_mac() {
  download Zack-macos.zip
  check_bin
  [ -w "$APPS" ] || APPS="$HOME/Applications"
  mkdir -p "$APPS" 2>/dev/null && [ -w "$APPS" ] || fail "$APPS cannot be written, so nothing was installed"
  app="$APPS/Zack.app"
  take_lock
  if [ -e "$app" ] && ! grep -q "$ID" "$app/Contents/Info.plist" 2>/dev/null; then
    fail "$app is another app. Move it away, then run this again"
  fi
  # On the same disk, so that the last step is a rename.
  new="$APPS/.zack-new.$$"
  rm -rf "$new"
  ditto -x -k "$tmp/Zack-macos.zip" "$new" || fail 'the app could not be unpacked'
  [ -x "$new/Zack.app/Contents/MacOS/zack-app" ] || fail 'the download holds no app'
  if [ "$(readlink "$held" || :)" != "$$" ]; then busy; fi
  if [ -e "$app" ]; then
    mv "$app" "$new/old.app" 2>/dev/null || fail "$app cannot be replaced, so it stays as it is"
  fi
  mv "$new/Zack.app" "$app" || fail 'the app could not be put in its place'
  rm -rf "$new" 2>/dev/null || say "The earlier version is still in $new"
  new=
  drop_lock
  place_command "$app/Contents/Resources/bin/zack" link
  say "Zack is in $APPS"
}
install_linux() {
  [ "$arch" = x86_64 ] || fail "there is no Linux build for $arch yet. See $ORIGIN/download"
  if [ -n "$screen" ]; then
    download Zack-linux-x64.tar.gz
    check_bin
    tar -xzf "$tmp/Zack-linux-x64.tar.gz" -C "$tmp"
    place_command "$tmp/Zack/bin/zack" copy
    "$tmp/Zack/bin/zack-app" --install-linux >/dev/null || fail 'the app could not be installed'
    say 'Zack is in your applications'
  else
    download "zack-$arch-$os"
    check_bin
    place_command "$tmp/zack-$arch-$os" copy
    say "Installed $BIN/zack"
  fi
}
# The app and the command sign in at the server they came from.
remember() {
  (umask 077 && mkdir -p "$root" && printf '%s\n' "$ORIGIN" >"$root/server") 2>/dev/null ||
    say "$root cannot be written, so Zack asks for its server"
}
running() { have pgrep && pgrep -x zack-app >/dev/null 2>&1; }
open_app() {
  if running; then say 'Zack is open. Quit it and open it again to use the new version'; return; fi
  if [ "$os" = apple-darwin ]; then open -a "$app"; else
    (cd "$HOME" && nohup "$HOME/.local/bin/zack-app" >/dev/null 2>&1 &)
  fi
}

# Removes one file or app whole. What cannot go is named at the end and does not stop the rest.
stay=
remove() {
  if [ ! -e "$1" ] && [ ! -h "$1" ]; then return 0; fi
  if [ -w "${1%/*}" ] && rm -rf "$1" 2>/dev/null; then return 0; fi
  stay="$stay
  $1"
}
uninstall() {
  if [ -x "$BIN/zack" ]; then "$BIN/zack" disconnect || say 'Some sign-ins could not be ended, see above'; fi
  remove "$root/server"
  rmdir "$root" 2>/dev/null || :
  viewer=
  for app in "$APPS/Zack.app" "$HOME/Applications/Zack.app"; do
    if [ -x "$app/Contents/MacOS/zack-app" ]; then viewer="$app/Contents/MacOS/zack-app"; fi
  done
  if [ -x "$HOME/.local/bin/zack-app" ]; then viewer="$HOME/.local/bin/zack-app"; fi
  # Edits that never reached the server exist nowhere else.
  kept=
  if [ -d "$data" ]; then
    for file in "$data"/*.sqlite3; do
      [ -e "$file" ] || continue
      left=x
      if [ -n "$viewer" ]; then left=$("$viewer" --unsent "$file" 2>/dev/null | tr -d ' \n') || left=x; fi
      if [ "$left" = '[]' ]; then
        for part in "$file" "$file-wal" "$file-shm"; do remove "$part"; done
      else kept="$kept
  $file"; fi
    done
    remove "$data/theme"
    rmdir "$data" 2>/dev/null || :
  fi
  if [ -x "$HOME/.local/bin/zack-app" ]; then "$HOME/.local/bin/zack-app" --uninstall-linux >/dev/null 2>&1 || :; fi
  remove "$HOME/.local/bin/zack-app"
  for app in "$APPS/Zack.app" "$HOME/Applications/Zack.app"; do
    if grep -q "$ID" "$app/Contents/Info.plist" 2>/dev/null; then remove "$app"; fi
  done
  remove "$BIN/zack"
  if grep -qsF "$MARK" "$profile"; then
    grep -vF "$MARK" "$profile" >"$tmp/profile" || :
    # Without the empty line that came with it. The file keeps its mode and its links.
    awk 'NR > 1 { print line } { line = $0 } END { if (line != "") print line }' "$tmp/profile" >"$tmp/clean"
    if ! { cat "$tmp/clean" >"$profile"; } 2>/dev/null; then
      stay="$stay
  the line in $profile that ends with $MARK"
    elif [ ! -s "$profile" ]; then rm -f "$profile" 2>/dev/null || :; fi
  fi
  if [ -n "$kept" ]; then
    say "These files hold edits that never reached the server, so they stayed:$kept"
  fi
  if [ -n "$stay" ]; then fail "everything else is removed, but these cannot be changed by you:$stay"; fi
  say 'Zack is removed'
}

main() {
  platform
  new='' held='' app=''
  tmp=$(mktemp -d)
  trap cleanup EXIT
  trap 'exit 1' HUP INT TERM
  case "${1:-}" in
    '') ;;
    --uninstall) uninstall; exit 0 ;;
    *) fail "unknown option $1. There is only --uninstall" ;;
  esac
  [ -n "$BASE" ] && [ -n "$KEY" ] || fail "this server has no signed release yet. See $ORIGIN/setup.md"
  have curl || fail 'curl is required'
  if [ "$os" = apple-darwin ]; then install_mac; else install_linux; fi
  on_path
  remember
  # Only for people who install for somebody else, and for tests.
  [ -z "${ZACK_NO_CONNECT:-}" ] || exit 0
  "$BIN/zack" connect --url "$ORIGIN" || failed=1
  if [ -n "$screen" ]; then open_app; fi
  [ -z "${failed:-}" ] || exit 1
}

main "$@"
