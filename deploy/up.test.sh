#!/bin/sh
# Runs up.sh the way a person does, in a copy of this folder:
#   ZACK_IMAGE=<an image on this computer> deploy/up.test.sh
set -eu
: "${ZACK_IMAGE:?name an image on this computer}"
export ZACK_IMAGE ZACK_NAME="zack-up-test-$$" ZACK_PORT="${ZACK_PORT:-3917}"
dir=$(mktemp -d)
cp "$(dirname "$0")/up.sh" "$(dirname "$0")/compose.yml" "$dir"
cd "$dir"
fail() { echo "FAILED: $1" >&2; docker compose logs >&2 2>&1 || true; exit 1; }
clean() { if [ -f .env ]; then docker compose down -v --timeout 5 >/dev/null 2>&1 || true; fi; rm -rf "$dir"; }
trap clean EXIT
refused() { if ./up.sh "$1" >refused.txt 2>&1; then fail "$2"; fi; cat refused.txt; }
# What a second run must not change: the secrets, and which containers run since when.
state() { sha256sum .env; docker compose ps -q | sort | xargs docker inspect -f '{{.Name}} {{.Id}} {{.State.StartedAt}}'; }

refused https://zack.example.com "an address instead of a domain has to stop"
[ ! -e .env ] || fail "a refused start must not leave a .env"

./up.sh || fail "the first run"
curl -fsS "http://localhost:$ZACK_PORT/api/health" || fail "not healthy"
echo
[ "$(stat -c %a .env)" = 600 ] || fail ".env can be read by others"

before=$(state)
./up.sh || fail "the second run"
[ "$(state)" = "$before" ] || fail "the second run changed something"

refused other.example.com "another domain has to stop"
[ "$(state)" = "$before" ] || fail "the refused domain changed something"
echo "up.sh works"
