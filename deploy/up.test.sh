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

if DOCKER_HOST=unix:///nowhere ./up.sh; then fail "a start without Docker"; fi
[ ! -e .env ] || fail "keys, although Docker did not answer"
# .env counts, whatever the shell has.
ZACK_REQUEST_SECRET_KEY=another DB_PASSWORD=another ./up.sh > "$dir/first" || fail "the first run"
grep -qxF "ZACK_REQUEST_SECRET_KEY=$(docker compose exec -T zack printenv ZACK_REQUEST_SECRET_KEY)" .env || fail "the server has another key than .env"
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
mv backup.sh real.sh
printf '#!/bin/sh\nexit 1\n' > backup.sh && chmod +x backup.sh
if ./restore.sh --replace "$backup"; then fail "a restore, although what is here could not be saved"; fi
docker compose up -d --wait zack
people Cleo || fail "Zack does not run any more after that"
unset ZACK_IMAGE # The backup names its own.
mv ../scripts/restore-epoch.sql "$dir"
since() { docker inspect --format '{{.State.StartedAt}}' "$(docker compose ps --quiet zack)"; }
running=$(since)
if ./restore.sh --replace "$backup"; then fail "a restore without one of its files"; fi
[ "$running" = "$(since)" ] || fail "a missing file, and Zack was stopped"
mv "$dir/restore-epoch.sql" ../scripts
# Nobody may write any more while what is here gets saved.
printf '#!/bin/sh\n! curl -s "%s/api/health" && exec ./real.sh "$@"\n' "$url" > backup.sh
ZACK_NAME=another DB_PASSWORD=another ./restore.sh --replace "$backup" > "$dir/restored" || fail "the restore"
cat "$dir/restored"
if grep -q /start/ "$dir/restored"; then fail "a link, although there is an owner"; fi
people Mara || fail "the backup did not come back"
saved=$(sed -n 's/^What was here is saved in //p' "$dir/restored")
cp -R "$backup" "$dir/damaged"
echo >> "$dir/damaged/.env"
if ./restore.sh --replace "$dir/damaged"; then fail "a damaged .env"; fi
./restore.sh --replace "$saved" || fail "the restore of what was there"
people Cleo || fail "what was there did not come back"
# Halfway it turns out that the backup is no good. Then what was here runs again.
echo broken > "$backup/zack.dump"
for file in zack.dump .env; do sha256sum < "$backup/$file"; done > "$backup/zack.dump.sha256"
if ./restore.sh --replace "$backup"; then fail "a backup that is no good"; fi
people Cleo || fail "what was here does not run again"
# Not even what was here comes back. Then the last line has the command for it.
mv ../scripts/restore-v2.sh "$dir" && echo 'exit 1' > ../scripts/restore-v2.sh
if ./restore.sh --replace "$saved" 2> "$dir/said"; then fail "a restore that cannot work"; fi
mv "$dir/restore-v2.sh" ../scripts
# The data comes back, only the last start fails. Then the data stays.
mv up.sh real-up.sh && printf '#!/bin/sh\nexit 1\n' > up.sh && chmod +x up.sh
again=$(tail -1 "$dir/said" | sed 's/.*: //')
if sh -c "$again" 2> "$dir/said"; then fail "a start that cannot work"; fi
mv real-up.sh up.sh
sh -c "$(tail -1 "$dir/said" | sed 's/.*: //')" || fail "no command to start it: $(cat "$dir/said")"
people Cleo || fail "the data did not stay"
echo "up.sh, backup.sh and restore.sh work"
