#!/usr/bin/env bash
# publish-feed.sh against a small GitHub made of folders: "Latest" is a release of something else.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
hub=$(mktemp -d)
port=47812
python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$hub" > /dev/null 2>&1 & server=$!
trap 'kill $server; rm -rf "$hub"' EXIT
rel=$hub/releases/download
base=http://127.0.0.1:$port/releases/download
mkdir -p "$hub/bin" "$rel" "$hub/releases/latest/download"

# gh, as far as publish-feed.sh uses it. A file named `immutable` freezes a release as GitHub does.
cat > "$hub/bin/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
echo "$*" >> "$HUB/asked"
rel=$HUB/releases/download
case "$1 $2" in
  "release view") test -d "$rel/$3" ;;
  "release create") mkdir "$rel/$3" ;;
  "release download")
    [ "$4 $5" = "--pattern latest.json" ]
    [ "$6" = --dir ] && to=$7/latest.json || to=$7
    cp "$rel/$3/latest.json" "$to" ;;
  "release upload")
    [ ! -f "$rel/$3/immutable" ] || exit 1
    rm -f "$rel/$3/latest.json"
    if [ -f "$HUB/broken" ]; then rm "$HUB/broken"; exit 1; fi
    cp "$4" "$rel/$3/latest.json" ;;
  "api "*) test -f "$rel/${2##*/}/immutable" && echo true || echo false ;;
  *) echo "unknown: $*" >&2; exit 2 ;;
esac
GH
chmod +x "$hub/bin/gh"

release() { # release <version> <sequence>
  local d=$rel/v2-desktop-$1; mkdir -p "$d"; echo "app $1" > "$d/Zack.zip"
  # As rune-update-sign writes it.
  printf '{"schema":1,"app":"zack","artifact":"desktop","channel":"stable","sequence":%s,"release":{"version":"%s","rollout_percent":100,"targets":{"linux-x86_64-zst":{"url":"%s","size":9,"sha256":"","signature":""}}}}' \
    "$2" "$1" "$base/v2-desktop-$1/Zack.zip" > "$d/latest.json"
}
publish() { HUB=$hub PATH=$hub/bin:$PATH GH_REPO=duozokker/zack FEED=${FEED:-$base/app-updates/latest.json} TRIES=2 PAUSE=0 \
  "$here/publish-feed.sh" "$@" > "$hub/out" 2>&1; }
live() { sed 's/.*"version":"\([^"]*\)".*/\1/' "$rel/app-updates/latest.json" 2> /dev/null; }
bad=0
expect() { # expect <ok|no> <live version> <what>
  local got=$?; [ "$got" = 0 ] && got=ok || got=no
  if [ "$got $(live)" = "$1 $2" ]; then echo "ok    $3"; else echo "FAIL  $3: $got, live $(live)"; cat "$hub/out"; bad=1; fi
}
for _ in $(seq 50); do curl -fs "http://127.0.0.1:$port/" > /dev/null && break; sleep 0.1; done

echo '{"version":"0.6.1","platforms":{}}' > "$hub/releases/latest/download/latest.json"
release 0.2.0 5
publish v2-desktop-0.2.0;       expect ok 0.2.0 "the first release makes the channel"
grep -q -- '^release create app-updates --prerelease --latest=false' "$hub/asked"; expect ok 0.2.0 "which never becomes the latest release"
release 0.2.1 6
publish v2-desktop-0.2.1;       expect ok 0.2.1 "the next one replaces the feed"
publish v2-desktop-0.2.1;       expect ok 0.2.1 "publishing it again changes nothing"
publish v2-desktop-0.2.0;       expect no 0.2.1 "an older one does not come back"
publish --check 0.2.1;          expect ok 0.2.1 "the check alone agrees"
publish --check 0.2.0;          expect no 0.2.1 "and knows another version"
release 0.2.2 7; : > "$hub/broken"
publish v2-desktop-0.2.2;       expect ok 0.2.2 "an upload that breaks off is repeated"
release 0.2.3 8; rm "$rel/v2-desktop-0.2.3/Zack.zip"
publish v2-desktop-0.2.3;       expect no 0.2.2 "a feed without its download stays out"
mkdir "$rel/v2-desktop-0.2.4"; cp "$hub/releases/latest/download/latest.json" "$rel/v2-desktop-0.2.4/"
publish v2-desktop-0.2.4;       expect no 0.2.2 "another app's feed stays out"
publish desktop-v0.6.1;         expect no 0.2.2 "a release of something else is refused"
FEED=http://127.0.0.1:$port/releases/latest/download/latest.json publish --check 0.2.2
                                expect no 0.2.2 "the address of the latest release would have failed"
FEED=https://github.com/duozokker/zack/releases/latest/download/latest.json publish v2-desktop-0.2.2
                                expect no 0.2.2 "and an app that looks there cannot be published"
release 0.2.5 9; : > "$rel/app-updates/immutable"
publish v2-desktop-0.2.5;       expect no 0.2.2 "an immutable channel is reported"
grep -q immutable "$hub/out";   expect ok 0.2.2 "with its reason"
exit $bad
