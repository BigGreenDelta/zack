#!/bin/sh
# Saves everything a Zack needs, into a new private folder, and prints that folder:
#   backup.sh                 in your home folder
#   backup.sh /mnt/backups    somewhere else
# restore.sh takes that folder.
set -eu
umask 077
to=$(cd "${1:-$HOME}" && pwd)
cd "$(dirname "$0")"
unset ZACK_NAME ZACK_PORT ZACK_IMAGE ZACK_DOMAIN COMPOSE_PROFILES DB_PASSWORD # .env counts
db() { docker compose exec -T db "$@"; }
new=$(mktemp -d "$to/zack-backup-$(date +%Y-%m-%d)-XXXXXX")
trap 'rm -rf "$new"; echo "No backup was made." >&2' EXIT
trap 'exit 130' HUP INT TERM

# With exactly the image that runs here. "latest" is another one after the next release.
id=$(docker inspect --format '{{.Image}}' "$(docker compose ps --all --quiet zack)")
image=$(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$id" | head -1)
grep -v '^ZACK_IMAGE=' .env > "$new/.env"
echo "ZACK_IMAGE=${image:-$id}" >> "$new/.env"
docker manifest inspect "${image:-$id}" >/dev/null 2>&1 ||
  echo "No registry gave the image ${image:-$id}. If only this computer has it, the backup only comes back here." >&2

db pg_dump -U zack --format=custom zack > "$new/zack.dump"
db pg_restore --list < "$new/zack.dump" > /dev/null
for file in zack.dump .env; do db sha256sum < "$new/$file"; done > "$new/zack.dump.sha256"
trap - EXIT
echo "$new"
