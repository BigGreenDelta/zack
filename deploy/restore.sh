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
value() { sed -n "s/^$1=//p" "$from/.env" | tail -1; }
name=$(value ZACK_NAME) image=$(value ZACK_IMAGE)
if [ -n "$replace" ]; then
  grep -qxF "ZACK_NAME=$name" .env || stop "The Zack in $(pwd) is not $name."
elif [ -e .env ] || docker volume inspect "${name}_db" >/dev/null 2>&1; then
  stop "There already is a Zack here. To put the backup in its place: $0 --replace $from"
fi

# Everything that can be missing or damaged, before anything here changes.
docker image inspect "$image" >/dev/null 2>&1 || docker pull --quiet "$image" >/dev/null ||
  stop "The version of the backup is not to be had: $image"
sum=$(docker run --rm -i --network none --entrypoint sha256sum "$image" < "$from/zack.dump")
[ "${sum%% *}" = "$(cut -d ' ' -f 1 "$from/zack.dump.sha256")" ] || stop "$from/zack.dump is damaged."
saved=
if [ -n "$replace" ]; then
  saved=$(./backup.sh "$(dirname "$from")") || stop "Could not save the Zack that runs here."
  echo "What was here is saved in $saved"
fi

# The certificate stays, only the database goes.
clear() { docker compose down; docker volume rm "${name}_db"; rm -f .env; }
trap 'set +e; clear >/dev/null 2>&1; echo "Nothing was restored.${saved:+ Bring back what was here with: $0 $saved}" >&2' EXIT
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
trap - EXIT
./up.sh
