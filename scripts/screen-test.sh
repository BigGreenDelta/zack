#!/usr/bin/env bash
# An agent on one computer opens an editor on the screen of another one, types into it and reads it back. Real
# listeners, a real server and its relay, the real cua-driver, and an X11 display of its own.
#
#     DATABASE_URL=postgres://… scripts/screen-test.sh
#
# Needs xvfb, openbox, dbus, at-spi2-core, mousepad, xdotool and, for cua-driver, github.com.
set -euo pipefail
cd "$(dirname "$0")/.."
for name in Xvfb openbox dbus-run-session mousepad xdotool; do
  command -v "$name" >/dev/null || { echo "screen-test: $name is missing" >&2; exit 1; }
done
place=$(mktemp -d)
trap 'kill "${display:-}" 2>/dev/null || true; rm -rf "$place"' EXIT
# It picks a free number and tells it.
Xvfb -displayfd 3 -screen 0 1280x800x24 -nolisten tcp 3>"$place/number" 2>"$place/xvfb.log" &
display=$!
for _ in $(seq 100); do [ -s "$place/number" ] && break; sleep 0.1; done
[ -s "$place/number" ] || { cat "$place/xvfb.log" >&2; exit 1; }
export DISPLAY=:$(cat "$place/number") GTK_MODULES=gail:atk-bridge NO_AT_BRIDGE=0
unset WAYLAND_DISPLAY XAUTHORITY
# .cargo/config.toml lets no test reach the network. This one gets cua-driver.
export HTTPS_PROXY=
export XDG_CONFIG_HOME=$place/config XDG_CACHE_HOME=$place/cache GSETTINGS_BACKEND=memory
# shellcheck disable=SC2016 # the inner shell reads its own variables
dbus-run-session -- bash -c '
  gsettings set org.gnome.desktop.interface toolkit-accessibility true 2>/dev/null || true
  openbox & manager=$!
  code=0
  cargo test --locked -p zack-server --test full_stack_e2e -- --ignored --nocapture a_real_program_is_used_over_the_road || code=$?
  kill "$manager" 2>/dev/null || true
  exit "$code"
'
