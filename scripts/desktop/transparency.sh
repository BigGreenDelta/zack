#!/usr/bin/env bash
# Switches "Reduce transparency" off on a Mac that nobody uses, such as one of GitHub's. For capture-glass.sh.
#   scripts/desktop/transparency.sh <desk>
set -uo pipefail
desk=$1
[ -n "${CI:-}" ] || { echo "This changes a system setting. Only in CI."; exit 1; }
off() { [ "$("$desk" reduced)" = false ]; }
off && exit 0
defaults write com.apple.universalaccess reduceTransparency -bool false; sleep 2
off && { echo "transparency is on, by defaults"; exit 0; }
killall cfprefsd universalaccessd 2> /dev/null; sleep 3
off && { echo "transparency is on, after a restart of the service"; exit 0; }
open "x-apple.systempreferences:com.apple.Accessibility-Settings.extension?Seeing_Display"; sleep 5
"$desk" press "$(pgrep -x "System Settings" | head -1)" "Reduce transparency"; sleep 2; killall "System Settings"
off && echo "transparency is on, by its switch"
