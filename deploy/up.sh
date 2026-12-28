#!/bin/sh
# Starts Zack, or updates it:
#   up.sh                    on this computer, at http://localhost:3000
#   up.sh zack.example.com   on a server, with a certificate
# The first run writes .env with fresh secrets. After that, .env counts.
# Only for the first run: ZACK_PORT=3100 takes another port, ZACK_NAME=zack2 makes a second Zack,
# ZACK_IMAGE=zack starts an image you built yourself.
set -eu
umask 077
unset CDPATH
stop() { printf '%s\n' "$@" >&2; exit 1; }
cd "$(dirname "$0")"
here=$(pwd)
docker compose version >/dev/null 2>&1 || stop "Zack needs Docker with Compose: https://docs.docker.com/get-docker"

usage="Give only the domain, like zack.example.com"
[ $# -le 1 ] || stop "$usage"
domain=$(printf %s "${1:-}" | tr '[:upper:]' '[:lower:]')
case $domain in
'') [ $# -eq 0 ] || stop "$usage" ;;
*[!a-z0-9.-]* | [.-]* | *[.-] | *..*) stop "$usage" ;;
*[a-z]*.* | *.*[a-z]*) ;;
*) stop "$usage" ;;
esac

port=${ZACK_PORT:-} name=${ZACK_NAME:-} image=${ZACK_IMAGE:-}
# Compose prefers what the shell exports. Here the file counts.
unset ZACK_PORT ZACK_NAME ZACK_IMAGE ZACK_DOMAIN ZACK_REQUEST_SECRET_KEY ZACK_PREVIOUS_REQUEST_SECRET_KEY ZACK_KEY_EPOCH \
  ZACK_GITHUB_WEBHOOK_SECRET DB_PASSWORD RESEND_API_KEY RESEND_FROM \
  COMPOSE_FILE COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_ENV_FILES COMPOSE_DISABLE_ENV_FILE

value() { sed -n "s/^$1=//p" "$2" | tail -1; }
good_port() { case $1 in '' | *[!0-9]* | 0* | ??????*) return 1 ;; esac; [ "$1" -le 65535 ]; }
good_name() { case $1 in '' | *[!a-z0-9_-]* | [_-]*) return 1 ;; esac; }
# Prints the first line of a settings file that is missing or cut off.
broken() {
  good_name "$(value ZACK_NAME "$1")" || { echo ZACK_NAME; return; }
  grep -q '^ZACK_DOMAIN=' "$1" || { echo ZACK_DOMAIN; return; }
  good_port "$(value ZACK_PORT "$1")" || { echo ZACK_PORT; return; }
  # The password is part of an address, so it has only plain characters.
  case $(value DB_PASSWORD "$1") in *[!A-Za-z0-9_-]*) echo DB_PASSWORD; return ;; ????????????????*) ;; *) echo DB_PASSWORD; return ;; esac
  key=$(value ZACK_REQUEST_SECRET_KEY "$1")
  case $key in *[!A-Za-z0-9+/=]*) key= ;; esac
  [ ${#key} -eq 44 ] || { echo ZACK_REQUEST_SECRET_KEY; return; }
  if [ -n "$(value ZACK_DOMAIN "$1")" ]; then
    [ "$(value COMPOSE_PROFILES "$1")" = server ] || echo COMPOSE_PROFILES
  fi
}

if [ ! -e .env ] && [ ! -L .env ]; then
  if [ -z "$name" ]; then
    # zack/deploy is "zack", other/deploy is "zack-other"
    folder=$here
    [ "$(basename "$folder")" != deploy ] || folder=$(dirname "$folder")
    name=$(basename "$folder" | tr '[:upper:]' '[:lower:]' | tr -d '\n' | tr -c 'a-z0-9_-' '-')
    case $name in zack*) ;; *) name=zack-$name ;; esac
  fi
  good_name "$name" || stop "ZACK_NAME needs small letters, digits, - or _"
  port=${port:-3000}
  good_port "$port" || stop "ZACK_PORT needs a number from 1 to 65535"

  # A database keeps its first password. New secrets for an old one would lock it.
  volumes=$(docker volume ls -q) || stop "Docker does not answer."
  others=$(docker ps -aq --filter "label=com.docker.compose.project=$name") || stop "Docker does not answer."
  if [ -n "$others" ] || printf '%s\n' "$volumes" | grep -qxF "${name}_db"; then
    folder=$(docker ps -a --filter "label=com.docker.compose.project=$name" \
      --format '{{.Label "com.docker.compose.project.working_dir"}}' | head -1)
    stop "There already is a Zack named $name on this computer, but its .env is not in $here." \
      "To go on with it, use the folder it was started in${folder:+: $folder}" \
      "If that is gone, put the .env from your backup here. Only that file has the password of its database." \
      "For a second Zack, give it a name and a port: ZACK_NAME=zack2 ZACK_PORT=3100 $0"
  fi

  password=$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')
  key=$(head -c 32 /dev/urandom | base64 | tr -d '\n')
  profile=
  [ -z "$domain" ] || profile=server
  new=
  trap '[ -z "$new" ] || rm -f "$new"' EXIT
  trap 'exit 130' HUP INT TERM
  # Private from the first byte. It gets its name when it is whole, and only if the name is free.
  new=$(mktemp "$here/.env.XXXXXX")
  cat > "$new" <<EOF
ZACK_NAME=$name
# Empty: only on this computer, at http://localhost:<port>
ZACK_DOMAIN=$domain
COMPOSE_PROFILES=$profile
ZACK_PORT=$port
${image:+ZACK_IMAGE=$image}
# The database and this file belong together. Back up both.
DB_PASSWORD=$password
# Opens every stored key.
ZACK_REQUEST_SECRET_KEY=$key
# Mail for sign-in codes, through resend.com
RESEND_API_KEY=
RESEND_FROM=
EOF
  bad=$(broken "$new")
  [ -z "$bad" ] || stop "Could not make $bad on this computer. Nothing was changed."
  ln "$new" .env || stop "Could not write $here/.env. Nothing was changed."
  rm -f "$new"
  new=
else
  if [ ! -f .env ] || [ ! -r .env ]; then stop "$here/.env is not a file that can be read."; fi
  bad=$(broken .env)
  [ -z "$bad" ] || stop "$bad is missing or incomplete in $here/.env" \
    "Put the line back from your backup. Nothing was changed."
  now=$(value ZACK_DOMAIN .env)
  [ -z "$domain" ] || [ "$domain" = "$now" ] || stop "This Zack already runs at another address: ${now:-localhost}"
  same() { [ -z "$2" ] || [ "$2" = "$3" ] || stop "This Zack has $1=$3. To change it, edit $1 in $here/.env and run up.sh again."; }
  same ZACK_PORT "$port" "$(value ZACK_PORT .env)"
  same ZACK_NAME "$name" "$(value ZACK_NAME .env)"
  same ZACK_IMAGE "$image" "$(value ZACK_IMAGE .env)"
  chmod go-rwx .env
fi

domain=$(value ZACK_DOMAIN .env)
origin=http://localhost:$(value ZACK_PORT .env)
[ -z "$domain" ] || origin=https://$domain
image=$(value ZACK_IMAGE .env)
image=${image:-ghcr.io/duozokker/zack:latest}

case $image in
*/*)
  docker compose pull --quiet || {
    docker image inspect "$image" >/dev/null 2>&1 || stop "Could not download $image. Run up.sh again when it is reachable."
    echo "Could not look for a newer version. Starting the one that is here."
  } ;;
esac
start() {
  docker compose up -d --wait --quiet-pull && return
  docker compose logs --tail 20 zack >&2 || true
  stop "Zack did not start. If its port is taken, change ZACK_PORT in $here/.env and run up.sh again."
}
start
echo "Zack runs at $origin"

# A server without people has a link in its log. Whoever opens it is the owner.
page() { docker compose exec -T zack curl -fsS -H 'X-Forwarded-Proto: https' "http://127.0.0.1:3000$1" 2>/dev/null; }
link() { docker compose logs --no-log-prefix zack 2>&1 | grep -o "$origin/start/[A-Za-z0-9_-]*" | tail -1; }
if page / | grep -q 'Nobody is here yet'; then
  owner=$(link || true)
  if [ -z "$owner" ] || ! page "${owner#"$origin"}" >/dev/null; then
    # It works for an hour. A new start makes a new one.
    docker compose restart zack
    start
    owner=$(link || true)
  fi
  echo "Nobody is here yet. Open this link within an hour, and you are the owner:"
  echo "$owner"
fi
