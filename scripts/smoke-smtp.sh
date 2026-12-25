#!/usr/bin/env bash
# Checks SMTP delivery of a built Zack image against real mail servers
# (Mailpit) in containers. Needs Docker, curl, jq and openssl on this machine:
#
#   docker build -t zack . && scripts/smoke-smtp.sh zack
#
# SMOKE_NAME prefixes the containers, SMOKE_NETWORK joins an existing Docker
# network, SMOKE_PORT is the first of seven ports used on 127.0.0.1.
set -euo pipefail
image="${1:?Usage: scripts/smoke-smtp.sh <zack image>}"
name="${SMOKE_NAME:-zack-smtp-smoke}"
port="${SMOKE_PORT:-3180}"
network="${SMOKE_NETWORK:-$name}"
mailpit="${SMOKE_MAILPIT:-axllent/mailpit}"
tmp="$(mktemp -d)"
step="start"
containers=("$name-db" "$name-mail" "$name-plain" "$name-zack" "$name-wrong" "$name-refused" "$name-local" "$name-local-mail")
cleanup() {
  docker rm -f -v "${containers[@]}" >/dev/null 2>&1 || true
  [[ -n "${SMOKE_NETWORK:-}" ]] || docker network rm "$network" >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT
trap 'printf "FAIL %s\n" "$step" >&2; docker logs "$name-zack" 2>&1 | tail -20 >&2' ERR
pass() { printf 'PASS %s\n' "$step"; }
[[ -n "${SMOKE_NETWORK:-}" ]] || docker network create "$network" >/dev/null

# Throwaway certificate and passwords for this run only.
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=$name-mail" \
  -addext "subjectAltName=DNS:$name-mail" -keyout "$tmp/key.pem" -out "$tmp/cert.pem" 2>/dev/null
password="$(openssl rand -hex 12)"
wrong="$(openssl rand -hex 12)"
echo "$password" >"$tmp/password"
echo "zack:$password" >"$tmp/users"
chmod 755 "$tmp" && chmod 644 "$tmp"/*

run() { docker run -d --network "$network" -v "$tmp:/smtp:ro" "$@" >/dev/null; }
# zack <name> <port> <docker options...>: a production server with its own database.
zack() {
  local container="$1" at="$2"
  shift 2
  docker exec "$name-db" createdb -U zack "$container"
  run --name "$container" -e "DATABASE_URL=postgres://zack:zack@$name-db:5432/$container" \
    -e "BETTER_AUTH_SECRET=$(openssl rand -hex 24)" -e ZACK_ALLOWED_EMAILS=toni@example.test \
    -e "SMTP_FROM=Zack <zack@example.test>" -e NODE_EXTRA_CA_CERTS=/smtp/cert.pem "$@" "$image"
}
until_ok() { for _ in $(seq 60); do "$@" >/dev/null 2>&1 && return; sleep 0.5; done; return 1; }
healthy() { until_ok curl -fsS "http://127.0.0.1:$1/api/health"; }
# ask <port> <origin>: asks for a sign-in code, prints the HTTP status.
ask() {
  curl -sS -o "$tmp/answer" -w '%{http_code}' -H "origin: $2" -H 'content-type: application/json' \
    --data '{"email":"toni@example.test","type":"sign-in"}' "http://127.0.0.1:$1/api/auth/email-otp/send-verification-otp"
}
# The answer is the same for every address, so a failed mail shows only in the log.
logged() { docker logs "$1" 2>&1 | grep "$2"; }
# mail <mailpit port> <recipient>: the newest mail to this address, as JSON.
mail() {
  local id
  id="$(curl -fsS "http://127.0.0.1:$1/api/v1/search?query=to:$2" | jq -er '.messages[0].ID')"
  curl -fsS "http://127.0.0.1:$1/api/v1/message/$id"
}

run --name "$name-db" -e POSTGRES_USER=zack -e POSTGRES_PASSWORD=zack postgres:18
run --name "$name-mail" -p "127.0.0.1:$((port + 1)):8025" "$mailpit" --smtp-auth-file /smtp/users \
  --smtp-tls-cert /smtp/cert.pem --smtp-tls-key /smtp/key.pem --smtp-require-starttls
run --name "$name-plain" -p "127.0.0.1:$((port + 2)):8025" "$mailpit" --smtp-auth-accept-any --smtp-auth-allow-insecure
until_ok docker exec "$name-db" pg_isready -h 127.0.0.1 -U zack

origin="http://127.0.0.1:$port"
login=(-e SMTP_PORT=1025 -e SMTP_USER=zack)
zack "$name-zack" "$port" -p "127.0.0.1:$port:3000" -e "BETTER_AUTH_URL=$origin" \
  -e "SMTP_HOST=$name-mail" "${login[@]}" -e SMTP_PASSWORD_FILE=/smtp/password
zack "$name-wrong" $((port + 3)) -p "127.0.0.1:$((port + 3)):3000" -e "BETTER_AUTH_URL=$origin" \
  -e "SMTP_HOST=$name-mail" "${login[@]}" -e "SMTP_PASSWORD=$wrong"
zack "$name-refused" $((port + 4)) -p "127.0.0.1:$((port + 4)):3000" -e "BETTER_AUTH_URL=$origin" \
  -e "SMTP_HOST=$name-plain" "${login[@]}" -e "SMTP_PASSWORD=$password"
# Zack and its mail server share one network namespace, as in one pod.
public=https://zack.example.com
zack "$name-local" $((port + 5)) -p "127.0.0.1:$((port + 5)):3000" -p "127.0.0.1:$((port + 6)):8025" \
  -e "BETTER_AUTH_URL=$public" -e SMTP_HOST=127.0.0.1 -e SMTP_PORT=1025
docker run -d --name "$name-local-mail" --network "container:$name-local" "$mailpit" >/dev/null

step="sign-in with a code mailed over STARTTLS"
healthy "$port"
[[ "$(ask "$port" "$origin")" == 200 ]]
code="$(mail $((port + 1)) toni@example.test | jq -r .Text | grep -oE '\b[0-9]{6}\b' | head -1)"
curl -fsS -c "$tmp/cookie" -H "origin: $origin" -H 'content-type: application/json' \
  --data "{\"email\":\"toni@example.test\",\"otp\":\"$code\"}" "$origin/api/auth/sign-in/email-otp" >/dev/null
op() { curl -fsS -b "$tmp/cookie" -H 'content-type: application/json' --data "$2" "$origin/api/v1/op/$1"; }
op me '{}' | jq -e '.data.role == "owner"' >/dev/null
pass

step="invitation arrives in HTML and text"
op invite.create '{"email":"jonas@example.test"}' >/dev/null
until_ok mail $((port + 1)) jonas@example.test
mail $((port + 1)) jonas@example.test | jq -e --arg link "$origin/willkommen?token=" \
  '(.Text | contains($link)) and (.HTML | contains("/willkommen?token=")) and (.MessageID | endswith("@example.test"))' >/dev/null
sent() { op invite.list '{}' | jq -e '.data.invitations[0].delivery == "sent"'; }
until_ok sent
pass

step="wrong password is logged without the password"
healthy $((port + 3))
ask $((port + 3)) "$origin" >/dev/null
until_ok logged "$name-wrong" 'the login failed'
docker logs "$name-wrong" >"$tmp/log" 2>&1
if grep -qF "$wrong" "$tmp/log"; then false; fi
pass

step="server without STARTTLS is refused"
healthy $((port + 4))
ask $((port + 4)) "$origin" >/dev/null
until_ok logged "$name-refused" 'no encrypted connection'
curl -fsS "http://127.0.0.1:$((port + 2))/api/v1/messages" | jq -e '.total == 0' >/dev/null
pass

step="mail server on loopback without encryption or login, public https address"
healthy $((port + 5))
until_ok curl -fsS "http://127.0.0.1:$((port + 6))/api/v1/messages"
[[ "$(ask $((port + 5)) "$public")" == 200 ]]
mail $((port + 6)) toni@example.test | jq -e '.Text | test("[0-9]{6}")' >/dev/null
pass
