#!/usr/bin/env bash
# Puts the signed feed of a published release where installed apps look, and proves it is there.
#
#   scripts/desktop/publish-feed.sh <v2-desktop-X.Y.Z>    copy, then check
#   scripts/desktop/publish-feed.sh --check <X.Y.Z>       only check, needs no rights
#
# Installed apps keep their address for good. It belongs to one release of its own, CHANNEL below,
# so no other release can take it over, whatever GitHub calls "Latest". Needs gh, jq and curl.
set -euo pipefail

channel=app-updates
here=$(cd "$(dirname "$0")" && pwd)
# The address the app is built with, from the app.
feed=${FEED:-$(sed -n 's/^const FEED: &str = "\(.*\)";$/\1/p' "$here/../../crates/zack-app/src/platform/update.rs")}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
die() { echo "$*" >&2; exit 1; }
[ -n "$feed" ] || die "No feed address in platform/update.rs."

# identity <file> <version>: this file is the feed of Zack's desktop app at that version.
identity() {
  jq -e --arg v "$2" '.app == "zack" and .artifact == "desktop" and .channel == "stable" and .release.version == $v' "$1" > /dev/null 2>&1
}
said() { jq -r '"app \(.app), artifact \(.artifact), version \(.release.version)"' "$1" 2> /dev/null || echo "no feed"; }
get() { curl -fsSL --retry 2 --max-time 30 -H 'Cache-Control: no-cache' -o "$2" "$1"; }

# check <version> [file]: what an installed app reads now, waiting for GitHub's cache.
check() {
  local tries=${TRIES:-20}
  for ((i = 1; ; i++)); do
    if get "$feed" "$work/live.json" 2> "$work/why" && identity "$work/live.json" "$1" &&
      { [ -z "${2:-}" ] || cmp -s "$2" "$work/live.json"; }; then
      echo "$feed: $(said "$work/live.json")"
      return
    fi
    [ "$i" -lt "$tries" ] || break
    sleep "${PAUSE:-15}"
  done
  cat "$work/why" >&2
  die "$feed does not serve version $1 of Zack. It says: $(said "$work/live.json"). Installed apps stay old."
}

if [ "${1:-}" = --check ]; then
  TRIES=1 check "${2:?version}"
  exit
fi

tag=${1:?tag of the release}
version=${tag#v2-desktop-}
[ "$version" != "$tag" ] || die "$tag is not a release of the v2 desktop app."
case $feed in
  "https://github.com/${GH_REPO:?}/releases/download/$channel/latest.json" | http://127.0.0.1:*) ;;
  *) die "The app looks at $feed, which is not the channel of $GH_REPO." ;;
esac
gh release download "$tag" --pattern latest.json --dir "$work" ||
  die "$tag has no latest.json. Were the update keys set when it was built?"
new=$work/latest.json
identity "$new" "$version" || die "latest.json of $tag is something else: $(said "$new")"

# Every download it promises has to be there before the first app hears of it.
jq -r '.release.targets[].url' "$new" | sort -u > "$work/urls"
[ -s "$work/urls" ] || die "latest.json of $tag offers no download."
while read -r url; do
  curl -fsSLI --retry 2 --max-time 60 -o /dev/null "$url" || die "Missing: $url. Is $tag published?"
done < "$work/urls"

if gh release view "$channel" --json tagName > /dev/null 2>&1; then
  [ "$(gh api "repos/$GH_REPO/releases/tags/$channel" --jq '.immutable // false')" = false ] ||
    die "The release $channel is immutable, so its feed can never change. See docs/DEPLOY.md."
  # An app refuses a lower number than it has seen, so an older feed would only stop updates.
  if gh release download "$channel" --pattern latest.json --output "$work/old.json" 2> /dev/null; then
    old=$(jq '.sequence // 0' "$work/old.json")
    [ "$(jq '.sequence' "$new")" -gt "$old" ] || cmp -s "$new" "$work/old.json" ||
      die "The channel already has $(said "$work/old.json"), from a later build than $tag."
  fi
else
  gh release create "$channel" --prerelease --latest=false --title "Update channel of the Zack app" \
    --notes "Not a version. Installed apps read latest.json here to find the newest one. Do not delete or rename this release."
fi
# gh deletes the old file before it sends the new one, so a failed upload is tried again.
for try in 1 2 3; do
  ! gh release upload "$channel" "$new" --clobber || break
  [ "$try" -lt 3 ] || die "The upload failed. If the channel has no latest.json now, run this again."
  sleep "${PAUSE:-15}"
done
check "$version" "$new"
