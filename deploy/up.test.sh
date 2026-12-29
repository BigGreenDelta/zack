#!/bin/sh
# Runs the three commands the way a person does, in a copy of this folder, with a real server:
#   ZACK_IMAGE=<an image> deploy/up.test.sh
set -eu
: "${ZACK_IMAGE:?name an image}"
export ZACK_NAME=zack-up-test-$$ ZACK_PORT="${ZACK_PORT:-3917}"
dir=$(mktemp -d) url=http://localhost:$ZACK_PORT
mkdir "$dir/deploy" "$dir/two" "$dir/scripts"
cp "$(dirname "$0")"/*.sh "$(dirname "$0")/compose.yml" "$(dirname "$0")/seccomp-chromium.json" "$dir/deploy"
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

# The web for agents: two containers that nobody outside reaches, and that do not reach the database.
has() { grep -qxE "$1" .env; }
web() { [ "$(docker compose --profile web --profile browser ps --quiet web browser searxng | wc -l)" = "$1" ] && curl -s "$url/api/health" | grep -q "\"web\":$2"; }
sonde() { docker compose exec -T zack sh -c 'curl -s -H "Authorization: Bearer $ZACK_WEB_TOKEN" -H "Content-Type: application/json" -d "$1" http://web:7317/api/scrape' - "$1"; }
grep -q 'two more containers' "$dir/first" || fail "nobody said that the web is there"
{ has 'ZACK_WEB_URL=http://web:7317' && has 'ZACK_WEB_TOKEN=[0-9a-f]{48}' && has 'COMPOSE_PROFILES=web' && web 2 true; } || fail "the web is not there"
case $(docker compose ps --format '{{.Service}} {{.Ports}}' web searxng) in *'->'*) fail "a port of the web is open" ;; esac
[ "$(docker compose exec -T zack curl -s -o /dev/null -w '%{http_code}' -d '{}' http://web:7317/api/scrape)" = 401 ] || fail "Sonde answers without its token"
if docker compose exec -T web bash -c 'exec 3<>/dev/tcp/db/5432' 2>/dev/null; then fail "Sonde reaches the database"; fi
docker compose exec -T web bash -c 'exec 3<>/dev/tcp/searxng/8080' || fail "Sonde does not reach SearXNG"
for inside in http://searxng:8080/ http://zack:3000/ http://169.254.169.254/latest/ http://127.0.0.1:7317/; do
  sonde "{\"url\":\"$inside\"}" | grep -q egress_blocked || fail "Sonde reads $inside"
done
# A .env from before it, whose last line has no end, on a computer that is too small. Its keys stay.
mkdir "$dir/bin"
real=$(command -v docker)
# Says about the memory what it is told, and is the real one for everything else.
memory() {
  cat > "$dir/bin/docker" << END
#!/bin/sh
[ "\$1" != info ] || { echo "$1"; exit $2; }
exec "$real" "\$@"
END
  chmod +x "$dir/bin/docker"
}
memory 2000000000 0
grep -vE '^#|^$|WEB|PROFILES' .env > "$dir/keys"
older() { printf %s "$(cat "$dir/keys")" > .env; }
keeps() { grep -vE '^#|^$|WEB|PROFILES' .env | cmp -s - "$dir/keys" && [ "$(stat -c %a .env)" = 600 ]; }
older
PATH="$dir/bin:$PATH" ./up.sh > "$dir/small" || fail "an update on a small computer"
{ has 'ZACK_WEB_URL=' && has 'COMPOSE_PROFILES=' && keeps && web 0 false; } || fail "the web on a small computer"
grep -q 'set ZACK_WEB_URL=http://web:7317' "$dir/small" || fail "nobody said how to add the web"
# Docker does not say how much memory there is.
for said in '' '<no value>'; do
  memory "$said" 1
  older
  PATH="$dir/bin:$PATH" ./up.sh > "$dir/unknown" || fail "Zack does not start where nobody knows the memory"
  { has 'ZACK_WEB_URL=' && web 0 false; } || fail "the web where nobody knows the memory"
done
older
./up.sh > "$dir/large" || fail "an update"
{ grep -q 'two more containers' "$dir/large" && keeps && web 2 true; } || fail "the web after an update"
[ "$(docker inspect --format '{{.HostConfig.LogConfig.Type}}' "$(docker compose ps --quiet searxng)")" = none ] || fail "SearXNG writes a log, and with it what people search for"
# The same address as people write it.
for same in http://web:7317/ '"http://web:7317"' "'http://web:7317/'"; do
  sed -i "s|^ZACK_WEB_URL=.*|ZACK_WEB_URL=$same|" .env
  ./up.sh > /dev/null || fail "ZACK_WEB_URL=$same"
  { has 'COMPOSE_PROFILES=web' && web 2 true; } || fail "no web with ZACK_WEB_URL=$same"
done
# Back to a version from before the web, whose health check does not name it.
printf '#!/bin/sh\ncase "$*" in *exec*/api/health) "%s" "$@" | sed "s/,\\"web\\":[a-z]*//" ;; *) exec "%s" "$@" ;; esac\n' "$real" "$real" > "$dir/bin/docker"
PATH="$dir/bin:$PATH" ./up.sh > "$dir/before" || fail "an older version does not start"
{ grep -q 'no web access yet' "$dir/before" && has 'COMPOSE_PROFILES=' && web 0 true; } || fail "containers for a Zack that has no web access"
# A token that cannot be one is not a question of the version.
sed -i 's|^ZACK_WEB_TOKEN=.*|ZACK_WEB_TOKEN=ü|' .env
./up.sh > "$dir/token" || fail "Zack does not start with a wrong token for the web"
{ grep -q 'ZACK_WEB_TOKEN' "$dir/token" && ! grep -q 'no web access yet' "$dir/token" && web 0 false; } || fail "nobody said that the token is wrong"
older
./up.sh > /dev/null || fail "a new token"
web 2 true || fail "the web with a new token"
# With a browser it is the other image, and never both.
now() { docker compose --profile web --profile browser ps --services | grep -E '^(web|browser)$' | tr '\n' ' '; }
tells() { curl -s "$url/api/health" | grep -q "\"browser\":$1"; }
{ has 'ZACK_WEB_BROWSER=' && [ "$(now)" = 'web ' ] && tells false; } || fail "a browser that nobody asked for"
sed -i 's|^ZACK_WEB_BROWSER=.*|ZACK_WEB_BROWSER="1" |' .env # Zack reads it without the quotes and the space
./up.sh > /dev/null || fail "ZACK_WEB_BROWSER=1"
{ has 'COMPOSE_PROFILES=browser' && [ "$(now)" = 'browser ' ] && web 2 true && tells true; } || fail "no browser"
case $(docker compose ps --format '{{.Ports}}' browser) in *'->'*) fail "a port of the browser is open" ;; esac
if docker compose exec -T browser bash -c 'exec 3<>/dev/tcp/db/5432' 2>/dev/null; then fail "the browser reaches the database"; fi
browser() { docker compose exec -T zack sh -c 'curl -s -X "$1" -H "Authorization: Bearer $ZACK_WEB_TOKEN" -H "Content-Type: application/json" ${3:+-d "$3"} "http://web:7317/api/sessions$2"' - "$@"; }
session=$(browser POST '' '{}' | grep -o 'sess_[a-z0-9]*' | head -1)
[ -n "$session" ] || fail "Chromium does not start in its container"
for inside in http://searxng:8080/ http://zack:3000/ http://169.254.169.254/latest/ http://127.0.0.1:7317/; do
  browser POST "/$session/act" "{\"action\":\"navigate\",\"url\":\"$inside\"}" | grep -q egress_blocked || fail "the browser opens $inside"
done
browser DELETE "/$session" > /dev/null
sed -i 's|^ZACK_WEB_BROWSER=.*|ZACK_WEB_BROWSER=|' .env
./up.sh > /dev/null || fail "without the browser again"
{ has 'COMPOSE_PROFILES=web' && [ "$(now)" = 'web ' ] && web 2 true && tells false; } || fail "the browser stays"
# Zack does not need it.
cp compose.yml "$dir/whole.yml"
sed 's|^    image: ghcr.io/duozokker/sonde:.*|    image: localhost:1/nothing|' "$dir/whole.yml" > compose.yml
./up.sh > "$dir/broken" || fail "Zack does not start without the web"
grep -q 'web access did not start' "$dir/broken" || fail "nobody said that the web is broken"
mv "$dir/whole.yml" compose.yml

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
