# Run the image yourself

`deploy/up.sh` starts everything on one machine, and [Host Zack](host.md) explains it. This page is for your own Postgres, another platform, or a setup of your own.

Zack is one container and one Postgres. Everything is in Postgres, so the container needs no volume. The tables change themselves at the start, and then `GET /api/health` answers 200.

**Run exactly one replica.** Live updates stay inside the process. An older version beside a newer one can lose what it does not know. So stop the old one before the new one starts.

## Start

- **The image** is `ghcr.io/duozokker/zack:<version>`, for x86-64 and ARM. `latest` is the newest release. A version that is published is never replaced.
- **Postgres** needs `pg_trgm` and `pgcrypto`. With `vector` Zack also finds text by its meaning.
- **Two logins:** `MIGRATION_DATABASE_URL` is the owner of the database, `DATABASE_URL` a member of the role `zack_runtime`. Do not let the server answer requests as a superuser, because that switches off the rules of the database about who sees which row.
- **TLS:** put a proxy in front that sets `X-Forwarded-Proto` and `X-Forwarded-For`, then set `ZACK_TRUST_PROXY=1` and `ZACK_PUBLIC_ORIGIN`.
- [All settings](settings.md)

[`compose.yml`](../deploy/compose.yml) shows a complete example. The first start prints a link in the log. Whoever opens it is the owner, so keep the log private until then.

If you filter outgoing connections, allow HTTPS to `*.push.apple.com`, `fcm.googleapis.com`, `updates.push.services.mozilla.com` and `*.notify.windows.com` for notifications on phones, and to the services that you connect.

## Back up and restore

`deploy/backup.sh` works only with the Postgres of `up.sh`. For your own, use the PostgreSQL tools of the same major version as the server and a login that owns the database and has `BYPASSRLS`. Pass passwords through the environment or a service file, never as an argument. `REPO` is the full path of this repository, `BACKUP_DIR` a private folder that exists, `SOURCE` and `EMPTY_TARGET` are names of databases.

1. Every day:

   ```sh
   DUMP="$BACKUP_DIR/zack-$(date -u +%Y%m%dT%H%M%SZ).dump"
   PGDATABASE="$SOURCE" "$REPO/scripts/backup-v2.sh" "$DUMP"
   ```

   Copy the dump and its `.sha256` file to another machine. Keep the vault key and its number (`ZACK_KEY_EPOCH`) somewhere else, for as long as you keep the dump.

2. To restore, stop Zack and keep the old database. Create an empty one with the same extensions and roles:

   ```sh
   PGDATABASE="$EMPTY_TARGET" "$REPO/scripts/restore-v2.sh" "$DUMP"
   ```

   This checks the dump and restores it in one step. It also tells every app to load its data again. If you restore a snapshot of your provider instead, run this before anybody connects:

   ```sh
   psql -X -1 -v ON_ERROR_STOP=1 -d "$EMPTY_TARGET" -f "$REPO/scripts/restore-epoch.sql"
   ```

3. Start one server with the restored database and the same vault key, still closed to the outside. It checks the key at the start. Compare the number of rows.

4. A restore also brings back sign-ins and access that somebody ended after the backup. End them again, then open the server. Some computers have to run `zack connect` again.

## Change the vault key

Every stored value knows the number of the key that sealed it.

1. Set the new key as `ZACK_REQUEST_SECRET_KEY` and the old one as `ZACK_PREVIOUS_REQUEST_SECRET_KEY`. Raise `ZACK_KEY_EPOCH` by one, to `2` the first time. Restart.
2. Once no server with the old settings runs, do this in the container:

   ```sh
   zack-server --rewrap-root   # prints: rewrapped rows: <count>
   ```

   It seals all values with the new key in one step. If something fails, nothing changes. Running it again is safe.
3. Remove `ZACK_PREVIOUS_REQUEST_SECRET_KEY`, keep `ZACK_KEY_EPOCH`, and restart. If a value still needs the old key, the server does not start and says which number is missing. Set the old key again and repeat step 2.

Browsers and agents that signed in before step 1 have to sign in again after step 3, and everybody turns on phone notifications again. If the old key leaked, do not wait before step 3.

## Search by meaning

The image contains a small embedding model (hs-embed-1, MIT, 187 MB). With it search finds a page when the question uses other words, or the other language. It runs inside the server: no text leaves it, and nothing is downloaded at the start. Its origin and licences are in `licenses/hs-embed-1`, in the image under `/app/licenses`.

- It needs the Postgres extension `vector` and 320 MB of free memory at the start. If one is missing, the server logs why and searches by words.
- `/api/health` names the model in `meta.search_model`, or `null` without one.
- After the first start the server reads all existing text once, with at most half of one core. Until a page has been read it is found by its words. New and changed text follows within seconds.
- `scripts/search-model.sh` downloads the two files and checks their digests. The image build needs access to huggingface.co for it.

## Limits and background work

- A statement, and the wait for a lock or a free connection, each take 14 seconds at most. A request takes about 15 seconds.
- The health check has a connection of its own and three seconds.
- Once at the start and then every hour, the server ends questions, suggestions and access whose time is over.
- `SIGTERM` ends the current work before the connections close.
- If Zack was not there when GitHub sent something, GitHub [does not send it again](https://docs.github.com/en/webhooks/using-webhooks/handling-failed-webhook-deliveries) by itself. Look at the deliveries of your GitHub app and send the failed ones again. The same one twice does no harm.

Coming from the first Zack, before this repository? [Move from Zack 1](from-v1.md)
