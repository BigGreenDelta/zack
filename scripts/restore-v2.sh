#!/usr/bin/env bash
# The target must be an empty, offline database with the same roles installed.
set -euo pipefail
: "${PGDATABASE:?Set PGDATABASE to a fresh, empty database}"
file=${1:?Usage: restore-v2.sh DUMP}
[[ $(sha256sum -- "$file") == "$(cat -- "$file.sha256")" ]] || { echo "Checksum mismatch" >&2; exit 1; }
# Feed the complete archive and the epoch change to one transaction. If dump
# conversion fails, psql sees EOF without COMMIT and rolls everything back.
{
    echo BEGIN\;
    pg_restore --no-owner --file=- "$file" || exit 1
    cat "$(dirname "$0")/restore-epoch.sql" || exit 1
    echo COMMIT\;
} | psql -X -v ON_ERROR_STOP=1 --dbname="$PGDATABASE"
