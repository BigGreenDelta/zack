#!/bin/sh
# Brings a backup back, with the version of Zack that made it:
#   restore.sh <folder>              on a computer without this Zack
#   restore.sh --replace <folder>    where it runs, for example after an update. Saves what is there first
# <folder> is what backup.sh printed.
set -eu
umask 077
stop() { printf '%s\n' "$@" "Nothing was changed." >&2; exit 1; }
replace=
[ "${1:-}" != --replace ] || { replace=1; shift; }
from=$(cd "${1:?Give the folder that backup.sh printed}" && pwd)
cd "$(dirname "$0")"
unset ZACK_NAME ZACK_PORT ZACK_IMAGE ZACK_DOMAIN COMPOSE_PROFILES DB_PASSWORD # .env counts
value() { sed -n "s/^$1=//p" "$from/.env" | tail -1; }
name=$(value ZACK_NAME) image=$(value ZACK_IMAGE)
server=none
[ ! -e .env ] || server=$(docker compose ps --all --quiet zack)
if [ -z "$server" ]; then
  stop "Here is a database without a server: a restore that was broken off, or a Zack that was taken down." \
    "If you need what is in it, start it with $(pwd)/up.sh. If not, delete it and start over:" \
    "(cd '$(pwd)' && docker compose down --volumes && rm .env) && $0 $from"
elif [ -n "$replace" ]; then
  grep -qxF "ZACK_NAME=$name" .env || stop "The Zack in $(pwd) is not $name."
elif [ -e .env ] || docker volume inspect "${name}_db" >/dev/null 2>&1; then
  stop "There already is a Zack here. To put the backup in its place: $0 --replace $from"
fi

# Everything that can be missing or damaged, before anything here changes.
for file in backup.sh up.sh ../scripts/restore-v2.sh ../scripts/restore-epoch.sql; do
  [ -r "$file" ] || stop "$(pwd)/$file is missing. Get it again with git."
done
docker image inspect "$image" >/dev/null 2>&1 || docker pull --quiet "$image" >/dev/null ||
  stop "The version of the backup is not to be had: $image"
for file in zack.dump .env; do
  docker run --rm -i --network none --entrypoint sha256sum "$image" < "$from/$file"
done | cmp -s - "$from/zack.dump.sha256" || stop "The backup is damaged, or somebody changed it: $from"
saved=
if [ -n "$replace" ]; then
  # Whatever somebody writes after the backup would be lost, so nobody can until this is over.
  trap 'docker compose start zack; stop "Could not save the Zack that runs here."' EXIT
  trap 'exit 130' HUP INT TERM
  docker compose stop zack
  saved=$(./backup.sh "$(dirname "$from")")
  echo "What was here is saved in $saved"
fi

# The certificate stays, only the database goes.
clear() { docker compose down && docker volume rm --force "${name}_db" && rm -f .env; }
failed() {
  set +e
  clear >/dev/null 2>&1
  echo "Nothing was restored.${saved:+ Bringing back what was here, from $saved}" >&2
  # 3: the data is back, and it has said what to do.
  [ -z "$saved" ] || ./restore.sh "$saved" >&2 || [ $? = 3 ] ||
    echo "That did not work. Everything that was here is in $saved. Bring it back with: $(pwd)/restore.sh $saved" >&2
  exit 1
}
trap failed EXIT
trap 'exit 130' HUP INT TERM
[ -z "$replace" ] || clear >/dev/null
cp "$from/.env" .env
docker compose up -d --wait db
db() { docker compose exec -T -e PGUSER=zack -e PGDATABASE=zack db "$@"; }
db mkdir /tmp/restore
for file in "$from/zack.dump" "$from/zack.dump.sha256" ../scripts/restore-v2.sh ../scripts/restore-epoch.sql; do
  docker compose cp "$file" db:/tmp/restore/
done
db psql -q -c 'CREATE ROLE zack_runtime NOLOGIN'
# It writes all of it or nothing.
db bash /tmp/restore/restore-v2.sh /tmp/restore/zack.dump > /dev/null
db rm -r /tmp/restore
trap 'echo "The data is back, but Zack does not run yet. Start it with: $(pwd)/up.sh" >&2; exit 3' EXIT
./up.sh
trap - EXIT
