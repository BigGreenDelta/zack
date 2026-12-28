#!/usr/bin/env bash
# PROBE, removed before review. probe-macos.sh <zack-app> <out>
set -uo pipefail
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1") out=$2; here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"; out=$(cd "$out" && pwd); work=$(mktemp -d); report=$out/report.txt; : > "$report"
note() { printf '%s\n' "$*" | tee -a "$report"; }
swiftc -O "$here/desk.swift" -o "$work/desk" || exit 2
swiftc -O "$here/backdrop.swift" -o "$work/backdrop" || exit 2
# A real app, so windows, focus and the glass classes behave as they do for people.
app=$work/Probe.app; mkdir -p "$app/Contents/MacOS"; cp "$bin" "$app/Contents/MacOS/zack-app"
cat > "$app/Contents/Info.plist" <<P
<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.zack.probe</string><key>CFBundleExecutable</key><string>zack-app</string><key>CFBundleName</key><string>Zack</string><key>CFBundlePackageType</key><string>APPL</string><key>NSHighResolutionCapable</key><true/></dict></plist>
P
codesign -s - --force "$app" 2>/dev/null
"$work/desk" mode >> "$report" & display=$!
trap 'kill $display 2>/dev/null' EXIT; sleep 4
note "$(sw_vers -productVersion) $(uname -m)"
system_profiler SPDisplaysDataType 2>/dev/null | tee -a "$report"
note "reduce transparency: $(defaults read com.apple.universalaccess reduceTransparency 2>&1 | tail -1)"
"$work/desk" move 5 700
mkfifo "$work/pipe"; "$work/backdrop" < "$work/pipe" & exec 3> "$work/pipe"
pid() { pgrep -f "$app/Contents/MacOS/zack-app" | head -1; }
start() { # start <theme> <glass>
  home=$(mktemp -d "$work/home.XXXX"); data="$home/Library/Application Support/zack-app"; mkdir -p "$data"
  echo "$1 steel" > "$data/theme"; echo '{"position":[160,110],"size":[1440,820],"scale":1.0,"maximized":false}' > "$data/window.json"
  open -n -a "$app" --env HOME="$home" --env ZACK_GLASS="$2" --stderr "$work/err" --args --mock
  for _ in $(seq 40); do read -r W X Y WW H <<< "$("$work/desk" window "$(pid)" 2>/dev/null)"; [ -z "${W:-}" ] || break; sleep 0.25; done; sleep 1.2
}
quit() { kill "$(pid)" 2>/dev/null; sleep 0.4; }
desktop() { screencapture -x "$out/$1.png"; }
back() { echo "$1" >&3; sleep 0.7; }
# A loud picture of our own: diagonal colour bands.
python3 - "$work/loud.png" <<'P'
import sys, zlib, struct, colorsys
w, h = 1920, 1080
rows = bytearray()
for y in range(h):
    rows.append(0)
    for x in range(w):
        k = ((x + y) // 160)
        r, g, b = colorsys.hsv_to_rgb((k * 0.27) % 1, 0.85, 1.0 if k % 2 else 0.55)
        rows += bytes((int(r * 255), int(g * 255), int(b * 255)))
c = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
open(sys.argv[1], "wb").write(b"\x89PNG\r\n\x1a\n" + c(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + c(b"IDAT", zlib.compress(bytes(rows), 6)) + c(b"IEND", b""))
P
wall=$(ls /System/Library/CoreServices/DefaultDesktop.heic "/System/Library/Desktop Pictures"/*.heic 2>/dev/null | head -1)
note "wallpaper $wall"

# 1. The proof: one picture.
back "$wall"; start glass sidebar:45:80; desktop proof; quit

# 2. What each material lets through, alone.
for m in sidebar popover under hud glass; do for t in dark light; do
  start "$t" "$m"
  for c in "#ffffff" "#000000"; do back "$c"; desktop "bare-$m-$t-${c#\#}"; done
  back "$work/loud.png"; desktop "bare-$m-$t-loud"
  back "$wall"; desktop "bare-$m-$t-wall"
  if [ "$m" = sidebar ]; then osascript -e 'tell application "Finder" to activate' > /dev/null 2>&1; sleep 0.8; desktop "bare-$m-$t-wall-inactive"; fi
  quit
done; done

# 3. With the app on it.
for m in sidebar:45:80 sidebar:20:70 under:20:70 hud:20:70 glass:20:70; do for t in glass light; do
  back "$wall"; start "$t" "$m"; n=${m//:/-}-$t; desktop "app-$n"
  osascript -e 'tell application "Finder" to activate' > /dev/null 2>&1; sleep 0.8; desktop "app-$n-inactive"; quit
done; done

# 4. Full screen, and the system switch.
start glass sidebar:20:70
osascript -e "tell application \"System Events\" to tell (first process whose unix id is $(pid)) to set value of attribute \"AXFullScreen\" of window 1 to true" > /dev/null 2>&1; sleep 2.5
desktop full-screen; quit; sleep 1
for how in "" sudo; do $how defaults write com.apple.universalaccess reduceTransparency -bool true 2>&1 | tee -a "$report"; done
note "reduce transparency now: $(defaults read com.apple.universalaccess reduceTransparency 2>&1 | tail -1)"
start glass sidebar:20:70; desktop reduced; quit
defaults delete com.apple.universalaccess reduceTransparency 2>/dev/null

# 5. Cost at rest: ten seconds, nobody touches anything.
back "$wall"
for v in none sidebar:20:70 glass:20:70; do
  start glass "$v"; sleep 5; p=$(pid); a=$(ps -o time= -p "$p"); sleep 10; b=$(ps -o time= -p "$p")
  note "cost $v: cpu $a -> $b, rss $(ps -o rss= -p "$p") KB, $(footprint -p "$p" 2>/dev/null | grep -m1 -i 'footprint:')"
  top -l 2 -s 3 -stats command,cpu,mem 2>/dev/null | grep -E "WindowServer|zack-app" | tail -2 >> "$report"; quit
done
exec 3>&-; tail -5 "$work/err" >> "$report" 2>/dev/null; exit 0
