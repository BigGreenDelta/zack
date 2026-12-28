#!/bin/sh
# Starts Zack, or updates it:
#   up.sh                    on this computer, at http://localhost:3000
#   up.sh zack.example.com   on a server, with a certificate
# The first run writes .env with fresh secrets. Later runs keep it.
set -eu
umask 077
cd "$(dirname "$0")"
docker compose version >/dev/null 2>&1 || { echo "Zack needs Docker with Compose: https://docs.docker.com/get-docker" >&2; exit 1; }

case ${1:-} in
*[!A-Za-z0-9.-]*) echo "Give only the domain, like zack.example.com" >&2; exit 1 ;;
esac

if [ ! -f .env ]; then
  domain=${1:-} port=${ZACK_PORT:-3000}
  if [ -n "$domain" ]; then
    set -- "https://$domain" server 1
  else
    set -- "http://localhost:$port" "" ""
  fi
  cat > .env.new <<EOF
ZACK_PUBLIC_ORIGIN=$1
ZACK_DOMAIN=$domain
ZACK_PORT=$port
COMPOSE_PROFILES=$2
ZACK_TRUST_PROXY=$3
DB_PASSWORD=$(openssl rand -hex 24)
# Opens every stored key. Keep a copy somewhere else.
ZACK_REQUEST_SECRET_KEY=$(openssl rand -base64 32)
# Mail for sign-in codes, through resend.com
RESEND_API_KEY=
RESEND_FROM=
EOF
  mv .env.new .env
elif [ -n "${1:-}" ] && ! grep -qxF "ZACK_DOMAIN=$1" .env; then
  echo "This Zack already runs at another address, see $(pwd)/.env" >&2
  exit 1
fi
origin=$(sed -n 's/^ZACK_PUBLIC_ORIGIN=//p' .env)

# An image you built yourself is not on any registry.
[ -n "${ZACK_IMAGE:-}" ] || docker compose pull --quiet
docker compose up -d --wait --quiet-pull
echo "Zack runs at $origin"

# A server without people prints one link to its log. Whoever opens it is the owner.
link=$(docker compose logs --no-log-prefix zack | grep -o "$origin/start/[A-Za-z0-9_-]*" | tail -1 || true)
[ -z "$link" ] || echo "If nobody owns it yet, open this link within an hour and you are the owner: $link"
