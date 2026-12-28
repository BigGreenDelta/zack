#!/bin/sh
# Tries server-image.sh against a registry on this computer:
#   server-image.test.sh <layout> <digest>
set -eu
tool=$(dirname "$0")/server-image.sh layout=$1 digest=$2 registry=zack-image-test-$$
fail() { echo "FAILED: $1" >&2; exit 1; }
docker run -d --rm --name "$registry" -p 127.0.0.1::5000 registry@sha256:a3d8aaa63ed8681a604f1dea0aa03f100d5895b6a58ace528858a7b332415373 >/dev/null
other=$(mktemp -d ./other.XXXXXX)
trap 'docker rm -f "$registry" >/dev/null; rm -rf "$other"' EXIT
name=localhost:$(docker port "$registry" 5000 | head -1 | cut -d : -f 2)/zack
for _ in 1 2 3 4 5 6 7 8 9 10; do curl -fs "http://${name%/zack}/v2/" >/dev/null && break; sleep 1; done

[ -z "$("$tool" digest "$name:1.0.0")" ] || fail "an image that is not there has no digest"
"$tool" push "$layout" "$digest" "$name" 1.0.0
"$tool" push "$layout" "$digest" "$name" 1.0.0 || fail "the same files again"
[ -z "$("$tool" digest "$name:latest")" ] || fail "a push must not touch latest"
"$tool" public "$name" "$digest" || fail "everybody can download it"
if "$tool" public "$name" "sha256:$(printf %064d 0)" 2>/dev/null; then fail "an image that is not there is not public"; fi
"$tool" tag "$name" "$digest" latest
[ "$("$tool" digest "$name:latest")" = "$digest" ] || fail "latest is what was tested"

# One byte more is another image.
cp -R "$layout/." "$other"
echo >> "$other/manifest.json"
if "$tool" push "$other" "$digest" "$name" 1.0.1 2>/dev/null; then fail "files that were not tested went out"; fi
changed=sha256:$(sha256sum "$other/manifest.json" | cut -d ' ' -f 1)
if "$tool" push "$other" "$changed" "$name" 1.0.0 2>/dev/null; then fail "a published version changed"; fi
[ "$("$tool" digest "$name:1.0.0")" = "$digest" ] || fail "a published version changed"
if "$tool" digest "localhost:1/zack:1.0.0" 2>/dev/null; then fail "a registry that does not answer is not an empty one"; fi

newest() { "$tool" newest; }
release() { printf '{"tagName":"%s","isDraft":%s,"isPrerelease":%s}' "$1" "$2" "$3"; }
f=false t=true
[ "$(echo "[$(release v2-desktop-1.9.0 $f $f),$(release v2-desktop-1.10.0 $f $f),$(release v2-desktop-1.11.0 $f $t),$(release v2-desktop-1.12.0 $t $f),$(release v2-desktop-2.0.0-rc.1 $f $f),$(release desktop-v9.0.0 $f $f)]" | newest)" = v2-desktop-1.10.0 ] || fail "the newest finished release"
[ -z "$(echo "[$(release v2-desktop-1.0.0 $f $t)]" | newest)" ] || fail "a prerelease is never the newest"
[ -z "$(echo '[]' | newest)" ] || fail "no release"
echo "server-image.sh works"
