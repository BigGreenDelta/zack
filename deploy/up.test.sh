#!/bin/sh
# Runs up.sh the way a person does, in a copy of this folder, with the real Docker and a real server:
#   ZACK_IMAGE=<an image> deploy/up.test.sh
# up.table.py has everything that can go wrong before Docker starts.
set -eu
: "${ZACK_IMAGE:?name an image}"
name=zack-up-test-$$ port=${ZACK_PORT:-3917} dir=$(mktemp -d)
url=http://localhost:$port
mkdir "$dir/one" "$dir/two"
for copy in one two; do cp "$(dirname "$0")/up.sh" "$(dirname "$0")/compose.yml" "$dir/$copy"; done
cd "$dir/one"
image=$ZACK_IMAGE
unset ZACK_IMAGE ZACK_PORT
fail() { echo "FAILED: $1" >&2; docker compose logs --tail 60 zack >&2 2>&1 || true; exit 1; }
clean() { cd "$dir/one"; if [ -f .env ]; then docker compose down -v --timeout 10 >/dev/null 2>&1 || true; fi; rm -rf "$dir"; }
trap clean EXIT
trap 'exit 130' HUP INT TERM
# What must not change: the secrets, and which containers run since when.
state() { sha256sum .env; docker compose ps -q | sort | xargs docker inspect -f '{{.Name}} {{.Id}} {{.State.StartedAt}}'; }
status() { curl -s -o "$dir/page" -w '%{http_code}' -b "$dir/cookies" -c "$dir/cookies" "$@"; }

ZACK_IMAGE=$image ZACK_NAME=$name ZACK_PORT=$port ./up.sh > "$dir/first" || fail "the first run"
cat "$dir/first"
[ "$(stat -c %a .env)" = 600 ] || fail ".env can be read by others"

# From this computer, not from inside the container.
for path in / /setup.md /download /api/health; do
  [ "$(status "$url$path")" = 200 ] || fail "$path does not open: $(cat "$dir/page")"
done
[ "$(status -H 'Host: rebind.example.test' "$url/")" = 403 ] || fail "another name for this computer has to stay outside"

# The last line makes the owner, once.
link=$(tail -1 "$dir/first")
case $link in "$url/start/"*) ;; *) fail "the last line is not the link of the owner: $link" ;; esac
[ "$(status "$link")" = 200 ] || fail "the link does not open"
csrf=$(sed -n 's/.*name="csrf" value="\([^"]*\)".*/\1/p' "$dir/page" | head -1)
[ "$(status -H "Origin: $url" --data-urlencode "csrf=$csrf" -d action=join -d name=Mara --data-urlencode email=mara@example.test "$link")" = 303 ] ||
  fail "nobody became the owner: $(cat "$dir/page")"
[ "$(status "$url/people")" = 200 ] || fail "the owner is not signed in"
grep -q Mara "$dir/page" || fail "the owner is not there"
[ "$(curl -s -o /dev/null -w '%{http_code}' "$link")" = 404 ] || fail "the link works twice"

# An agent can ask for its sign-in, and the hourly clean-up knows its workspace.
random() { head -c 32 /dev/urandom | base64 | tr -d '=\n' | tr '+/' '-_'; }
[ "$(status -d client_id=zack-cli -d device_label=test -d "code_challenge=$(random)" -d code_challenge_method=S256 \
  -d "proof_public_key=$(random)" "$url/oauth/device/code")" = 200 ] || fail "an agent cannot connect: $(cat "$dir/page")"
docker compose logs zack > "$dir/log" 2>&1
grep -q 'SweepReport.*failed: 0' "$dir/log" || fail "the clean-up did not run"
if grep -q 'sweep failed' "$dir/log"; then fail "the clean-up failed"; fi

before=$(state)
./up.sh > "$dir/second" || fail "the second run"
[ "$(state)" = "$before" ] || fail "the second run changed something"
if grep -q /start/ "$dir/second"; then fail "a link, although there is an owner"; fi
if ZACK_PORT=3918 ./up.sh; then fail "another port has to stop"; fi
if ./up.sh other.example.com; then fail "another domain has to stop"; fi

# The same name from another folder has other secrets.
cd "$dir/two"
if ZACK_IMAGE=$image ZACK_NAME=$name ZACK_PORT=3918 ./up.sh; then fail "a second Zack on the first one's database"; fi
[ ! -e .env ] || fail "a refused start left an .env"
cd "$dir/one"
[ "$(state)" = "$before" ] || fail "a refused start changed something"
[ "$(status "$url/people")" = 200 ] || fail "the first Zack stopped"
echo "up.sh works"
