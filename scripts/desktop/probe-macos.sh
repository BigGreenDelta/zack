#!/usr/bin/env bash
# PROBE, removed before review. probe-macos.sh <out>
set -uo pipefail
out=$1; here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"; out=$(cd "$out" && pwd); work=$(mktemp -d); report=$out/report.txt; : > "$report"
note() { printf '%s\n' "$*" | tee -a "$report"; }
for t in desk backdrop material; do swiftc -O "$here/$t.swift" -o "$work/$t" & done; wait
"$work/desk" mode >> "$report" & display=$!
trap 'kill $display 2>/dev/null' EXIT; sleep 4
note "$(sw_vers -productVersion) $(uname -m)"
shot() { screencapture -x "$out/$1.png"; }
reduced() { "$work/material" reduced; }
note "reduce transparency at first: $(reduced)"
"$here/transparency.sh" "$work/desk" 2>&1 | tee -a "$report"
note "reduce transparency now: $(reduced)"
if [ "$(reduced)" = true ]; then open "x-apple.systempreferences:com.apple.Accessibility-Settings.extension?Seeing_Display"; sleep 5; shot settings; "$work/desk" tree "$(pgrep -x "System Settings" | head -1)" > "$out/settings.txt"; killall "System Settings"; fi
"$work/desk" move 5 700
mkfifo "$work/b" "$work/m"; "$work/backdrop" < "$work/b" & exec 3> "$work/b"
"$work/material" < "$work/m" & exec 4> "$work/m"
sips -s format png /System/Library/CoreServices/DefaultDesktop.heic --out "$work/wall.png" > /dev/null
python3 "$here/loud.py" "$work/loud.png"
sleep 2
for t in dark light; do
  echo $t >&4
  for c in "#ffffff" "#000000" "#ff0000" "#00ff00" "#0000ff" "#808080" "$work/loud.png" "$work/wall.png"; do
    n=$(basename "${c#\#}" .png); echo "$c" >&3; sleep 1.5; shot "$t-$n"
  done
  osascript -e 'tell application "Finder" to activate' > /dev/null 2>&1; sleep 1; shot "$t-wall-inactive"
  osascript -e "tell application \"System Events\" to set frontmost of (first process whose name is \"material\") to true" > /dev/null 2>&1; sleep 0.6
done
exec 4>&-
for t in true false; do
  osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $t" -e 'tell application "Finder" to activate' -e 'tell application "Finder" to open home' > /dev/null 2>&1
  sleep 2; shot "finder-dark-$t"
done
exit 0
