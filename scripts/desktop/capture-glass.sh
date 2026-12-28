#!/usr/bin/env bash
# Zack's glass on a real Mac: over quiet and loud wallpapers, in front and behind, and what it costs.
#
#   scripts/desktop/capture-glass.sh <Zack.app> <out>
#
# Pictures and report.txt land in <out>. Exits with 1 if a check fails.
set -uo pipefail

app=$(cd "$1" && pwd) out=$2
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
report=$out/report.txt
: > "$report"
for t in desk backdrop; do swiftc -O "$here/$t.swift" -o "$work/$t" & done; wait
desk() { "$work/desk" "$@"; }
note() { printf '%s\n' "$*" | tee -a "$report"; }
bad=0
check() { local what=$1; shift; if "$@" > /dev/null 2>&1; then note "ok    $what"; else note "FAIL  $what"; bad=1; fi; }

desk mode >> "$report" & display=$!
trap 'kill $display 2>/dev/null' EXIT
sleep 4
desk move 5 700
mkfifo "$work/wall"
"$work/backdrop" < "$work/wall" & exec 3> "$work/wall"
sips -s format png /System/Library/CoreServices/DefaultDesktop.heic --out "$work/lake.png" > /dev/null
python3 "$here/loud.py" "$work/loud.png"
wall() { case $1 in lake | loud) echo "$work/$1.png" ;; *) echo "#$1" ;; esac >&3; sleep 1.2; }

pid() { pgrep -f "$app/Contents/MacOS/zack-app" | head -1; }
start() { # start <look> <glass, or nothing for its own> [x y width height]
  home=$(mktemp -d "$work/home.XXXX")
  data="$home/Library/Application Support/zack-app"
  mkdir -p "$data"
  echo "$1 steel${2:+ $1:$2}" > "$data/theme"
  printf '{"position":[%s,%s],"size":[%s,%s],"scale":1.0,"maximized":false}' "${3:-160}" "${4:-110}" "${5:-1440}" "${6:-820}" > "$data/window.json"
  open -n -a "$app" --env HOME="$home" --stderr "$work/err" --args --mock
  for _ in $(seq 40); do win; [ -z "$W" ] || break; sleep 0.25; done
  sleep 1.2
}
win() { W= X=0 Y=0 WW=0 H=0; [ -z "$(pid)" ] || read -r W X Y WW H <<< "$(desk window "$(pid)")"; }
quit() { kill "$(pid)" 2> /dev/null; sleep 0.4; }
events() { osascript -e "tell application \"System Events\" to tell (first process whose unix id is $(pid)) to $1" 2>> "$work/err"; }
menu() { events "click menu item \"$2\" of menu \"$1\" of menu bar 1" > /dev/null; sleep 0.4; }
behind() { osascript -e 'tell application "Finder" to activate' > /dev/null 2>&1; sleep 0.8; }
shot() { screencapture -x "$out/$1.png"; }
at() { desk pixel "$out/$1.png" "$2" "$3"; } # the sidebar is empty at 100 480, the panel at 1300 700
far() { # far <a> <b> <least>: two colours differ
  local a b; read -ra a <<< "$1"; read -ra b <<< "$2"
  local d=0 i n; for i in 0 1 2; do n=$((a[i] - b[i])); n=${n#-}; [ "$n" -le "$d" ] || d=$n; done; [ "$d" -ge "$3" ]
}

# Without transparency ----------------------------------------------------------------------------
# The Macs of GitHub run like this, a person's Mac does not.
note "reduce transparency at first: $(desk reduced)"
if [ "$(desk reduced)" = true ]; then
  for t in glass light; do wall loud; start "$t" 100; shot "reduced-$t"; quit; done
  start glass 100; for c in ffffff 000000; do wall $c; shot "reduced-$c"; done; quit
  check "without transparency the window is solid" test "$(at reduced-ffffff 260 590)" = "$(at reduced-000000 260 590)"
  "$here/transparency.sh" "$work/desk" | tee -a "$report"
fi
check "this Mac shows transparency" test "$(desk reduced)" = false

# Strengths and wallpapers --------------------------------------------------------------------------
for t in glass light; do
  for n in 0 50 100; do
    wall lake; start "$t" "$n"; shot "$t-$n-lake-active"
    behind; shot "$t-$n-lake-inactive"; quit
    [ "$n" != 0 ] || continue
    wall loud; start "$t" "$n"; shot "$t-$n-loud-active"
    for c in ffffff 000000; do wall $c; shot "$t-$n-$c-active"; done; quit
  done
  a=$(at "$t-100-ffffff-active" 260 590) b=$(at "$t-100-000000-active" 260 590)
  note "$t at 100, sidebar over white $a, over black $b, panel $(at "$t-100-ffffff-active" 1500 860) and $(at "$t-100-000000-active" 1500 860)"
  check "the desktop shines through $t" far "$a" "$b" 12
done

# Every other look, as it wants to be ------------------------------------------------------------------
for t in evening forest nocturne paper frost blossom; do wall lake; start "$t" ""; shot "look-$t"; quit; done

# Beside a window by Apple ----------------------------------------------------------------------------
for dark in true false; do
  t=$([ $dark = true ] && echo glass || echo light)
  osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $dark" > /dev/null 2>&1
  wall lake; start "$t" 60 60 90 1000 700
  osascript -e 'tell application "Finder"' -e 'activate' -e 'open folder "Applications" of startup disk' \
    -e 'set bounds of front window to {1090, 90, 1870, 790}' -e 'end tell' > /dev/null 2>&1
  sleep 1.5; shot "beside-finder-$t-finder-in-front"
  events 'set frontmost to true' > /dev/null; sleep 1; shot "beside-finder-$t-zack-in-front"
  osascript -e 'tell application "Finder" to close every window' > /dev/null 2>&1; quit
done
osascript -e 'tell application "System Events" to tell appearance preferences to set dark mode to true' > /dev/null 2>&1

# The slider, zoom, resizing, full screen ----------------------------------------------------------------
wall lake; start dark 0
osascript -e 'tell application "System Events" to keystroke "V"' > /dev/null 2>&1; sleep 0.8; shot slider-0
for _ in 1 2 3 4 5 6; do osascript -e 'tell application "System Events" to key code 126' > /dev/null 2>&1; done; sleep 0.8; shot slider-60
check "the slider turns a solid window into glass" far "$(at slider-0 164 590)" "$(at slider-60 164 590)" 4 # beside the popover
note "saved as: $(cat "$data/theme")"
desk drag 286 695 206 695; sleep 0.8; shot slider-by-pointer
check "and follows the pointer ($(cat "$data/theme"))" grep -qE "dark:(5|10|15|20|25)$" "$data/theme"
quit
start glass 100
for _ in 1 2 3; do menu View "Zoom In"; done; shot zoom-largest
menu View "Actual Size"; for _ in 1 2; do menu View "Zoom Out"; done; shot zoom-smallest; menu View "Actual Size"
screencapture -x -v -V 9 "$out/glass.mov" & film=$!
sleep 1.2; win
desk drag $((X + 150)) $((Y + 12)) $((X + 60)) $((Y + 60)); sleep 0.4; win
desk drag $((X + WW - 1)) $((Y + H - 1)) $((X + WW - 400)) $((Y + H - 220)); sleep 0.4; win
desk drag $((X + WW - 1)) $((Y + H - 1)) $((X + WW + 300)) $((Y + H + 150)); behind; events 'set frontmost to true' > /dev/null
wait $film; shot after-resizing
events 'set value of attribute "AXFullScreen" of window 1 to true' > /dev/null; sleep 2.5; shot full-screen
events 'set value of attribute "AXFullScreen" of window 1 to false' > /dev/null; sleep 2.5; shot after-full-screen
quit

# What it costs at rest -------------------------------------------------------------------------------
server() { ps -Ao time=,comm= | awk '/WindowServer$/ { print $1 }'; }
for n in 0 60 100 0 100; do
  wall lake; start glass "$n"; sleep 6; p=$(pid)
  a=$(ps -o time= -p "$p") sa=$(server); sleep 12; b=$(ps -o time= -p "$p") sb=$(server)
  note "at rest, glass $n: Zack's processor time $a to $b, WindowServer $sa to $sb, $(footprint -p "$p" 2> /dev/null | grep -m1 -oE 'Footprint: [0-9]+ [KMG]B')"
  quit
done

exec 3>&-
[ ! -s "$work/err" ] || { note "said meanwhile:"; grep -v ApplePersistence "$work/err" | sort -u | head -10 | tee -a "$report"; }
rm -rf "$work"
exit $bad
