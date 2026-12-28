#!/bin/sh
# Runs the three commands the way a person does, in a copy of this folder, with a real server:
#   ZACK_IMAGE=<an image> deploy/up.test.sh
set -eu
: "${ZACK_IMAGE:?name an image}"
export ZACK_NAME=zack-up-test-$$ ZACK_PORT="${ZACK_PORT:-3917}"
dir=$(mktemp -d) url=http://localhost:$ZACK_PORT
mkdir "$dir/deploy" "$dir/two" "$dir/scripts"
cp "$(dirname "$0")"/*.sh "$(dirname "$0")/compose.yml" "$dir/deploy"
cp "$(dirname "$0")"/../scripts/restore-* "$dir/scripts"
cp "$dir/deploy/up.sh" "$dir/deploy/compose.yml" "$dir/two"
cd "$dir/deploy"
fail() { echo "FAILED: $1" >&2; docker compose logs --tail 60 zack >&2 2>&1 || true; exit 1; }
trap 'cd "$dir/deploy"; docker compose down -v --timeout 10 >/dev/null 2>&1; rm -rf "$dir"' EXIT
trap 'exit 130' HUP INT TERM
status() { curl -s -o "$dir/page" -w '%{http_code}' -b "$dir/cookies" -c "$dir/cookies" "$@"; }
people() { [ "$(status "$url/people")" = 200 ] && grep -q "$1" "$dir/page"; }

./up.sh > "$dir/first" || fail "the first run"
cat "$dir/first"
[ "$(stat -c %a .env)" = 600 ] || fail ".env can be read by others"
# From this computer, not from inside the container.
for path in / /setup.md /download /api/health; do
  [ "$(status "$url$path")" = 200 ] || fail "$path does not open"
done
[ "$(status -H 'Host: rebind.example.test' "$url/")" = 403 ] || fail "another name for this computer has to stay outside"

# The last line makes the owner.
link=$(tail -1 "$dir/first")
[ "$(status "$link")" = 200 ] || fail "the last line is not the link of the owner: $link"
csrf=$(sed -n 's/.*name="csrf" value="\([^"]*\)".*/\1/p' "$dir/page" | head -1)
[ "$(status -H "Origin: $url" --data-urlencode "csrf=$csrf" -d action=join -d name=Mara --data-urlencode email=mara@example.test "$link")" = 303 ] ||
  fail "nobody became the owner: $(cat "$dir/page")"
people Mara || fail "the owner is not there"

if ZACK_PORT=3918 ./up.sh; then fail "another port has to stop"; fi
if ./up.sh other.example.com; then fail "another domain has to stop"; fi
if (cd "$dir/two" && ./up.sh); then fail "a second Zack on the database of the first"; fi

# What came after the backup is gone, and what was there before the restore is saved.
backup=$(./backup.sh "$dir") || fail "the backup"
docker compose exec -T db psql -qU zack -c "UPDATE actors SET name='Cleo' WHERE name='Mara'"
if ./restore.sh "$backup"; then fail "a restore over a Zack that is there"; fi
people Cleo || fail "a refused restore changed something"
unset ZACK_IMAGE # The backup names its own.
./restore.sh --replace "$backup" > "$dir/restored" || fail "the restore"
cat "$dir/restored"
if grep -q /start/ "$dir/restored"; then fail "a link, although there is an owner"; fi
people Mara || fail "the backup did not come back"
saved=$(sed -n 's/^What was here is saved in //p' "$dir/restored")
printf x >> "$backup/zack.dump"
if ./restore.sh --replace "$backup"; then fail "a damaged backup"; fi
./restore.sh --replace "$saved" || fail "the restore of what was there"
people Cleo || fail "what was there did not come back"
echo "up.sh, backup.sh and restore.sh work"
