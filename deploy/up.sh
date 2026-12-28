#!/bin/sh
# Starts Zack, or updates it:
#   up.sh                    on this computer, at http://localhost:3000
#   up.sh zack.example.com   on a server, with a certificate
# The first run writes .env with fresh secrets. After that, .env counts.
# Only for the first run: ZACK_PORT=3100 takes another port, ZACK_NAME=zack2 makes a second Zack,
# ZACK_IMAGE=zack starts an image you built yourself.
set -eu
umask 077
stop() { printf '%s\n' "$@" >&2; exit 1; }
cd "$(dirname "$0")"
unset ZACK_DOMAIN COMPOSE_PROFILES DB_PASSWORD # .env counts, not what is exported here
docker compose version >/dev/null 2>&1 || stop "Zack needs Docker with Compose: https://docs.docker.com/get-docker"
domain=$(printf %s "${1:-}" | tr '[:upper:]' '[:lower:]')
case $domain in *[!a-z0-9.-]*) stop "Give only the domain, like zack.example.com" ;; esac

if [ ! -f .env ]; then
  name=${ZACK_NAME:-zack}
  # A database keeps its first password. New secrets for an old one would lock it.
  volumes=$(docker volume ls --quiet)
  ! printf '%s\n' "$volumes" | grep -qxF "${name}_db" ||
    stop "There already is a Zack named $name on this computer. Use the folder it was started in, or put the .env from its backup here." \
      "For a second one: ZACK_NAME=zack2 ZACK_PORT=3100 $0"
  new=$(mktemp .env.XXXXXX)
  cat > "$new" <<EOF
ZACK_NAME=$name
# Empty: only on this computer, at http://localhost:<port>
ZACK_DOMAIN=$domain
COMPOSE_PROFILES=${domain:+server}
ZACK_PORT=${ZACK_PORT:-3000}
${ZACK_IMAGE:+ZACK_IMAGE=$ZACK_IMAGE}
# The database and this file belong together. Back up both.
DB_PASSWORD=$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')
# Opens every stored key.
ZACK_REQUEST_SECRET_KEY=$(head -c 32 /dev/urandom | base64)
# Mail for sign-in codes, through resend.com
RESEND_API_KEY=
RESEND_FROM=
EOF
  # Unlike mv, this never replaces a file.
  ln "$new" .env || { rm "$new"; exit 1; }
  rm "$new"
fi
for wanted in "ZACK_DOMAIN=$domain" "ZACK_PORT=${ZACK_PORT:-}" "ZACK_NAME=${ZACK_NAME:-}" "ZACK_IMAGE=${ZACK_IMAGE:-}"; do
  case $wanted in *=) ;; *) grep -qxF "$wanted" .env || stop "This Zack has another ${wanted%%=*}. Change it in $(pwd)/.env and run up.sh again." ;; esac
done
value() { sed -n "s/^$1=//p" .env | tail -1; }
domain=$(value ZACK_DOMAIN) pinned=$(value ZACK_IMAGE)
origin=http://localhost:$(value ZACK_PORT)
[ -z "$domain" ] || origin=https://$domain

[ -n "$pinned" ] || docker compose pull --quiet || echo "Could not look for a newer version. Starting the one that is here."
start() {
  # After a port was taken, Docker keeps a container without a network.
  broken=$(docker compose ps --all --quiet --status created --status exited)
  docker compose up -d --wait ${broken:+--force-recreate} && return
  docker compose logs --tail 20 zack >&2
  stop "Zack did not start. If its port is taken, change ZACK_PORT in $(pwd)/.env and run up.sh again."
}
start
version=$(docker inspect --format '{{index .Config.Labels "org.opencontainers.image.version"}}' "$(docker compose ps --quiet zack)")
echo "Zack ${version:+$version }runs at $origin"
[ -z "$pinned" ] || echo "It stays on this version because of ZACK_IMAGE in $(pwd)/.env"

# A server without people has a link in its log. Whoever opens it is the owner.
page() { docker compose exec -T zack curl -fsS -H 'X-Forwarded-Proto: https' "http://127.0.0.1:3000$1" 2>/dev/null; }
link() { docker compose logs --no-log-prefix zack 2>&1 | grep -o "$origin/start/[A-Za-z0-9_-]*" | tail -1; }
if page / | grep -q 'Nobody is here yet'; then
  owner=$(link)
  # It works for an hour. A new start makes a new one.
  { [ -n "$owner" ] && page "${owner#"$origin"}" >/dev/null; } || { docker compose restart zack; start; owner=$(link); }
  echo "Nobody is here yet. Open this link within an hour, and you are the owner:"
  echo "$owner"
fi
