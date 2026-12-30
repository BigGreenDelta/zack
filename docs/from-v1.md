# Move from Zack 1

For the few who ran the first Zack, a private TypeScript version from before this repository. It is called v1 here, and this Zack is called v2. If you started with this repository, you need nothing on this page.

The commands were written for Railway. Elsewhere, replace its steps with those of your host.

## Move the data

**This is not zero downtime.** v1 writes from timers, Slack and agents, so it has to stop before the final dump. The outage lasts from step 5 to step 9. Step 4 rehearses it and gives you the number to announce. Everything before step 5 leaves v1 running and untouched. The server has to start with the vault key of v1 as `ZACK_REQUEST_SECRET_KEY` and without `ZACK_PREVIOUS_REQUEST_SECRET_KEY`. The import seals all values with it as epoch 1, and with a previous key set the server would look for epoch 1 under the wrong one.

The commands need `pg_dump` and `pg_restore` 18, for example from the `postgres:18` image. Read passwords from the environment or `~/.pgpass`, never from the command line. `V1` and `V2_COPY` below are connection strings without a password.

### Before the day

1. **Check production.** These only read:

   ```sql
   SHOW server_version;
   SELECT name, default_version FROM pg_available_extensions WHERE name IN ('vector', 'pg_trgm', 'pgcrypto');
   SELECT pg_size_pretty(pg_database_size(current_database()));
   ```

   Without `vector`, v2 starts and search works without embeddings.

2. **Create the v2 database.** Add a second Postgres 18 service, `Postgres-v2`. Do not create the v2 database inside the v1 service. As its owner:

   ```sql
   CREATE DATABASE zack_v1_copy;   -- the restored dump, read by the importer
   CREATE DATABASE zack_v2;        -- the new database
   CREATE ROLE zack_runtime NOLOGIN;
   CREATE ROLE zack_app LOGIN IN ROLE zack_runtime;
   \password zack_app
   ```

   `DATABASE_URL` uses `zack_app`, `MIGRATION_DATABASE_URL` uses the owner. Railway's `postgres` login is a superuser and ignores row security. Serving requests with it would switch off tenant isolation in the database.

3. **Create the v2 service.** Add `zack-v2` from this repository, builder Dockerfile, health check `/api/health`, one replica, same region. Set [the variables](settings.md), with its generated `*.up.railway.app` address as `ZACK_PUBLIC_ORIGIN`. The first start creates the schema and prints a link for a first owner. Do not use it when you import. Restart the server after the import, so it finds the imported workspace.

4. **Rehearse.** Run steps 6 to 8 with a dump of the running v1. Dumping does not block v1. Write down the time each step takes. Then drop and recreate both databases and restart `zack-v2`, so the real run starts empty.

   Rehearse the domain move too, with a spare name such as `zack-next.example.com`: attach it to one service, move it to the other, and time the DNS change and certificate. We have not verified whether Railway accepts a name on the new service while the old one still holds it.

   Lower the TTL of the `zack` CNAME at Cloudflare to 60 s a day ahead.

### On the day

5. **Freeze v1.** Stop deployments of v1 and disconnect its repository from the service `web`, so no push can restart it. Note the current deployment ID, then remove the active deployment of `web`. Keep the service, its variables, its Postgres and its volume. Confirm that no v1 connection is left:

   ```sql
   SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid();
   ```

6. **Back up and restore.** The dump is the rollback point. Store a second copy off this machine. It contains personal data.

   ```sh
   umask 077
   pg_dump -Fc --no-owner --no-acl -d "$V1" -f zack-v1-final.dump
   sha256sum zack-v1-final.dump | tee zack-v1-final.dump.sha256
   pg_restore --list zack-v1-final.dump > /dev/null
   pg_restore --exit-on-error --no-owner --no-acl -d "$V2_COPY" zack-v1-final.dump
   ```

   `V2_COPY` is `zack_v1_copy` on the **new** service. The importer never reads the live v1 database.

7. **Migrate.** Open a shell in the running container with `railway ssh --service zack-v2`, so the vault key never leaves Railway. Import with the owner login:

   ```sh
   export DATABASE_URL="$MIGRATION_DATABASE_URL"
   zack migrate-v1 --from "$V2_COPY" --dry-run > /tmp/dry-run.json; echo "status $?"; cat /tmp/dry-run.json
   # Only when the report is clean:
   zack migrate-v1 --from "$V2_COPY" --apply > /tmp/apply.json; echo "status $?"; cat /tmp/apply.json
   ```

   The target is `DATABASE_URL`, the vault key is `ZACK_REQUEST_SECRET_KEY`. If v1 has `ZACK_PREVIOUS_REQUEST_SECRET_KEY` set, export it in this shell only, not as a variable of the service.

   The report is one line of JSON without any stored value:

   | Field | Meaning |
   |---|---|
   | `blockers` | Has to be `[]`. Each entry names a table, a row and a reason |
   | `unreadable_key_versions` | Has to be 0. `verified_key_versions` counts the ones that opened |
   | `tables` | `read`, `imported`, `unchanged` and `skipped` per v1 table |
   | `excluded`, `notes` | v1 tables that stay behind, and what was left out or changed, by reason. Each v1 column with content that v2 has no field for is named here |
   | `rest` | What came over in another shape and what only the archive keeps, see [below](#complete-an-earlier-import) |
   | `workspace` | The imported workspace. The server finds it at the next start |
   | `applied` | `true` only after the commit |

   Everything is written in one transaction. With any blocker `--apply` writes nothing and exits with status 1. A wrong setting exits with 2. The dry run exits with 0 even when it lists blockers, so read the report. Running `--apply` again adds nothing twice.

8. **Verify.** All of these have to hold:

   - Every `key_version` row was opened. The report shows counts only, never values.
   - Row counts match per table, and `max(num)` of the v1 tasks equals the highest v2 issue number. The next new issue gets a higher number.
   - No imported row points to something missing. `removed_login` rows arrived, so removed people stay out.
   - `/api/health` answers 200 and shows the expected commit.
   - One person signs in by mail. One old `zk_` token works against `/api/v1/ops`. One agent runs `zack connect`.
   - A member without access cannot see a private item, using the runtime login.
   - Ten pages and ten issues match v1 by eye.

9. **Switch.** Move `zack.example.com` from `web` to `zack-v2`, port 3000. Update the CNAME and the verification TXT record at Cloudflare. Set `ZACK_PUBLIC_ORIGIN` to `https://zack.example.com` and let the service restart. Check health on the public name, sign in again, and watch the logs for 15 minutes.

   v1 sessions and agent OAuth connections do not carry over. People sign in again and agents run `zack connect`. v1 paths that v2 does not serve, such as `/cli/*`, `/install.ps1` and `/mcp.readonly`, stop working. Tell people before step 5.

## Before importing project numbers or personal chats

Use the full `migrate-v1` command with the same restored copy and the intended target for both runs. The source login must see every row. An unused vault can have no workspace identity yet. In that case keep the same first owner across runs. A later vault identity must not start a second workspace.

Read the access changes in `blockers`. A person or agent going from no access or view to edit stops the import. Check `notes` before inviting anyone else. Project settings can give new members access that they would have lacked before.

Check `tables`, `excluded` and `saved_chats` against the copy. Earlier project numbers and duplicate chat addresses remain usable. Personal chat counts refer to source parts. A repeated import keeps subsequent edits, redactions and deletions. The restricted archive does not erase records that an older importer already wrote. Use an empty target for the first move.

Only the apply report counts citations to deleted chats and quotes without a matching passage, because the importer checks them against the saved transcripts after writing them.

Publishing a private page or transferring it to another owner does not give new readers access to its imported files, so they may see broken images.

Only the current owner of a page can open a file linked solely from an old version, and only if they also owned the page at import. Archiving the page closes that link.

Only readers of the imported draft proposal can open a file linked solely from that draft. Approving the draft gives other readers of the new issue no access to the file. If a shared issue, page or comment also linked to the file at import, its readers keep access even after the draft is rejected.

If v1 held at least one saved conversation, the explanations written by its source check stay behind for every page: warning texts, the text of corrections it proposed and the summaries of old digests. They can repeat words from a conversation. The page still says that it needs a review.

### Where to look after a fresh import

| Kind in v1 | Place in v2 | Carried over | Why |
|---|---|---|---|
| Standalone playbook | Wiki procedure | Yes | The steps, timing and defaults are instructions. Importing starts no work. |
| Task relation involving a draft | Draft proposal text | For active issues, or drafts with the same reviewer | Only issues can have live blockers. Two drafts share a relation only on their reviewer's private page. |
| Page link | Wiki links and backlinks | Yes, for accessible targets | The importer adds missing destinations under "Links from v1" using their current names. A link found only in an accepted fact goes there too, so the target keeps its backlink. |
| Personal pin | Restricted archive | No live pin | There is no per-actor wiki pin. A private page could expose the choice to a delegated agent. |
| File | Original page, issue, comment, draft proposal or page history | Where a readable parent survives | A copied address cannot grant access. The limits on drafts and old versions are above. |
| Open merge suggestion | Reviewer's inbox | For active shared pages | A 30-day notice identifies the two pages. There is no operation to merge them. |
| Project timeline entry | Project milestones and the timeline on a wiki page | For shared entries | Milestones keep their dates on the roadmap. Other events become dated notes or decisions. Entries from archived projects or tied to trashed tasks stay in the restricted archive only. |

An unresolved link, a private target that would be disclosed, and history with an uncertain audience stay subject to the archive rules below.

## Complete an earlier import

The first released importer gave every old version and name of a page the audience the page has today. In v1 pages could begin as drafts, and nothing in the imported rows proves which of the old ones were ever published. It also left behind contacts and what v2 keeps in another shape. The release with migrations `0009` and `0025` repairs the first, a command the second.

The commands need the `zack` of the release that is deployed. Its image has the importer built in, other builds of `zack` say that they have no database access. Before the deployment, build that image from the release commit and run it from there. `V2_COPY` is the v1 copy the workspace was imported from, `SCRATCH` and `LIVE` are the owner logins of the two v2 databases, with the passwords in `~/.pgpass`. The helpers need `bash`, `jq` and `psql`. Keep one shell open for all steps:

```sh
docker build -t zack-release .          # in a checkout of the release commit
name_of() { psql -XAt "$1" -c "SELECT current_database()||'@'||system_identifier FROM pg_control_system()"; }
counts() {   # rows of the tables that have to be the same after the deployment
  psql -qXAt -v ON_ERROR_STOP=1 "$1" -c "SET row_security=off" -c "SELECT t, (xpath('/row/n/text()', query_to_xml(format('SELECT count(*) AS n FROM %I', t), false, true, '')))[1]
    FROM unnest(ARRAY['workspaces','actors','issues','comments','pages','page_versions','memory_facts','requests','proposals','audit_events','secret_versions','migration_map']) t"
}
rest() {     # rest <name of the database> [options]
  docker run --rm --network host --user "$(id -u)" -v "$HOME/.pgpass:/pgpass:ro" -e PGPASSFILE=/pgpass -e DATABASE_URL \
    zack-release zack migrate-v1-rest --from "$V2_COPY" --target "$@"
}
same() { [ -s "$1" ] && diff "$1" "$2" || { echo "STOP: $1 and $2 are not the same"; false; }; }
clean() { jq -e '.blockers == []' "$1" > /dev/null || { echo "STOP: $1 is empty or has blockers"; false; }; }
numbers() { jq -S '{workspace,copy,kinds,archive,held_back,not_possible,removed_secrets}' "$1"; }
```

**Without `GO` or `DONE` at the end of a step, stop there.**

0. Name both databases, once, and read what it prints. Every later run gets the name it is meant for, prints server, database and workspace, and refuses any other database:

   ```sh
   SCRATCH_DB=$(name_of "$SCRATCH"); LIVE_DB=$(name_of "$LIVE"); echo "scratch $SCRATCH_DB, live $LIVE_DB"
   [ -n "$SCRATCH_DB" ] && [ -n "$LIVE_DB" ] && [ "$SCRATCH_DB" != "$LIVE_DB" ] && echo GO || { echo "STOP: one is missing or both are the same"; false; }
   ```

1. Stop writes, count, back up, and save the numbers that the later steps are compared with. For that, restore this backup into the scratch database:

   ```sh
   export DATABASE_URL="$SCRATCH"       # never the live database, this locks everything until it is done
   counts "$LIVE" > before.txt && counts "$SCRATCH" > scratch.txt && same before.txt scratch.txt &&
     rest "$SCRATCH_DB" --before-deploy > rest-before.json && clean rest-before.json && echo GO
   ```

   This runs the migrations the command needs and the whole work in one transaction and takes everything back. `newly_held_back` is what `0009` takes from other people, `kinds` and `archive` are what the command adds, `not_possible` is what reaches nobody. Read them, and keep `rest-before.json`. Without `GO`, do not deploy: nothing has happened yet. You can try this days before with an older backup, but only the numbers from after the write stop can be the same later.
2. Deploy, then count again. The rows have to be the same:

   ```sh
   archived() { psql -qXAt "$LIVE" -c "SET row_security=off" -c "SELECT count(*) FROM legacy_records"; }
   counts "$LIVE" > after.txt && same before.txt after.txt &&
     { [ "$(archived)" = 0 ] || { echo "STOP: there is no empty legacy_records, so this is not the new release"; false; }; } && echo GO
   ```

   A line in the `diff` means that somebody wrote after the backup, or that a migration did something it should not. Do not go on before you know which.

   `0009` leaves other people only what an imported page says in public today: versions with its current name, title and text, and its current name. Of a page that is private today they keep nothing. Everything else goes back to the owner of the page, who still reads all of it. Nothing somebody wrote is deleted, and nothing gives these rows back to others later. Text links that use a former name lead nowhere for others until somebody writes the current one. Facts keep the audience of their page.

   Each migration waits at most two seconds for a lock, and the start tries again for about a minute. If somebody holds a table longer, it says `migration lock contention persisted` and the new container stops. The migrations commit one by one, so the database can be left between them, for example with the old texts held back by `0009` and without the `legacy_records` of `0025`. Nothing is lost or half written. Keep the write stop and start **the same release** again, it goes on with the migration that failed. Do not start the old image: once one new migration is in, it refuses to start. The command below refuses to run until all it needs are in.
3. Run the command. Look first, still without writes. The report has to be clean and to have the numbers of step 1:

   ```sh
   export DATABASE_URL="$LIVE"
   rest "$LIVE_DB" > rest-dry.json && clean rest-dry.json && diff <(numbers rest-before.json) <(numbers rest-dry.json) && echo GO
   ```

   Without `GO`, stop here. A status other than 0 or a blocker means that the run could not even be tried. A line in the `diff` means that the database or the v1 copy is not the one from step 1. Find out which before anything is written, or do step 1 again with a new backup.

   Then apply. `apply_with` stands for this copy of v1, this database and this workspace, so a preview of another one is refused:

   ```sh
   rest "$LIVE_DB" --apply "$(jq -r .apply_with rest-dry.json)" > rest.json && clean rest.json &&
     diff <(numbers rest-dry.json) <(numbers rest.json) && echo DONE
   jq '[.archive[].written] | add' rest.json      # the same as: SELECT count(*) FROM legacy_records
   ```

   Without `DONE`, look at `rest.json`. With blockers, nothing was written. **If the report is missing or cut off, nobody knows whether the work was kept.** Never apply again on a guess, look again first:

   ```sh
   rest "$LIVE_DB" > rest-check.json && clean rest-check.json && jq '[(.kinds[].taken_over), (.archive[].written)] | add' rest-check.json
   ```

   `0` means that it was kept and is done. The numbers of `rest-dry.json` (`diff <(numbers rest-dry.json) <(numbers rest-check.json)`) mean that nothing was written, so apply with `apply_with` of `rest-check.json`. Anything else: stop. Let people write again when this is through.

Without `--apply` it does all the work and takes it back, so the counts are the real ones. A preview of `migrate-v1`, the import itself, does not do that work and says `not known in the preview` for these counts. Everything is one transaction: a run that stops writes nothing, and a second run finds nothing left to do. Other writes to the workspace wait while it runs and can time out, so choose a quiet time. It needs no vault key.

Three comparisons stand before the first write, and each stops the run:

- The digest covers the name of the source database and the columns, the number and the content of the rows of every table. Together with the database and the workspace it makes `apply_with`, which has to be the one of the preview.
- A workspace that was completed once takes nothing from another copy: `already repaired from copy ...`.
- Ids and digests of everything the first import recorded have to match the copy, in both directions. Contacts are not compared, they may come from a newer v1 with `migrate-v1 --contacts`. The ones that are there stay as v2 has them. It recorded nothing about questions, page suggestions, history and the other tables that only the archive keeps. That these are the ones of the import, only the dump the copy was made from can show.

| v1 | v2 |
|---|---|
| Done date, resolved mark | A comment on the issue, dated and signed as in v1 |
| Parent page | A link `part of` from the page to its parent, unless somebody placed the page in v2 |
| Verified on | A note among the facts of the page |
| Open question | A pending request with its deadline |
| Pending page suggestions | One proposal per page and reviewer, for shared pages, with all of them in it. It expires after seven days. One that rewrites the same lines as an earlier one is only in the archive |
| Backlog issue | 14 days from the run on, once, if no person changed it in v2 and it had less |
| Label that is several, with commas | The single labels, unless somebody in v2 has changed the labels of its issues |
| Contact and what was said | A contact of the project with its notes. A next step that is still a draft is not linked |
| Everything else, such as history, time entries, clients and sources | `legacy_records` |

`legacy_records` is an archive with row security. It says no by default. A row is for all owners of the workspace only if everything it names is proven to be shared in v1 and not private in v2 today, and for one person if everything private in it belongs to them: the owner of a private page, draft or meeting, the person asked, the people a list of readers names. What concerns a page itself always goes to the owner of the page. A row that names private things of two people, that does not say whose it is, that tells of a kind of thing the importer does not know, or whose person left v1 or v2, is left out and counted under `not_possible`. A request belongs to those who take part in it, also on a shared issue, so a v1 request between two people is counted there too. Nobody stands in. A private page without a known owner stops the preview with a blocker. Agents read nothing. Of the tables that were imported it keeps every column that v2 does not hold itself, with NULL, 0 and empty values as they were. A value that the import had to cut, trim, reorder or replace is there as it was too, for example a title over 180 characters or the old name of a key collection. No screen or operation shows the archive yet. Only `GET /api/v1/files/<id>` asks it who may fetch a file of version 1. Sessions, tokens and stored keys, with everything about them but the name and purpose of a collection, stay in v1, and anything that looks like a token or a password is cut out of the texts.

| Field | Meaning |
|---|---|
| `blockers` | Has to be `[]`. Anything here stops the run, for example a v1 copy other than the imported one |
| `target` | Server and database the run worked on |
| `apply_with` | What `--apply` has to name. Not there with `--before-deploy`, whose numbers are only to compare with |
| `copy` | Database, tables, rows and a digest of the v1 copy |
| `kinds` | Per kind `found`, `taken_over`, `already_there`, `changed_in_v2` (somebody changed the record, left or moved it, so it is left alone) and `archive_only` with the reason |
| `held_back` | Old versions, names, facts and links that only the owner of their page reads |
| `newly_held_back` | Only with `--before-deploy`: how many of them the migrations add |
| `archive` | `found`, `written` and `already_there` per v1 table |
| `not_possible` | What stays in v1 on purpose, by reason and table or `table.column`. Also the suggestions that contradict an earlier one, which are in the archive |
| `removed_secrets` | Values cut out of archived texts |

### Facts

Accepted facts inherit the audience of their page. Only the human owner of the page sees facts still waiting for review, even on a shared page. If the page has no owner, the import uses the person who created it or the person behind the creating agent, falling back to the workspace owner. The source label marks an unconfirmed fact when there is room. Rejected and reverted entries stay in the owner's archive.

The full import reports newly written unconfirmed facts under `pending_facts`, included in `tables.doc_entry.imported`. A repeat follows edits and review decisions on those entries until someone changes the fact in v2. The usual checks for other changes to the source still apply.

A fact can be older than the publication of its page. These are the imported facts that others read and that the page itself does not say word for word, for a later decision about them:

```sql
SELECT f.id, f.page_id, f.owner_id FROM memory_facts f
JOIN migration_map m ON m.workspace_id=f.workspace_id AND m.source_table='doc_entry' AND m.source_id=f.id::text
JOIN pages p ON p.workspace_id=f.workspace_id AND p.id=f.page_id
WHERE p.scope='workspace' AND f.scope='workspace' AND strpos(p.markdown,f.text)=0;
```

### Back to an older image

An older image does not start on this database: it refuses migrations it has no file for. Never delete rows from `_sqlx_migrations` and never drop tables to get around that. The next deployment would run those migrations again on tables that already have them. Either:

- **Build the old code with the new migrations.** In a separate checkout of the commit that ran before, take only the folder `migrations/` from the commit that was deployed (`git checkout <deployed commit> -- migrations`) and build that image. It starts, finds everything applied and changes nothing. What `0009` holds back stays held back.
- **Restore the backup.** Follow [Back up and restore](DEPLOY.md#back-up-and-restore): stop the service first, so nobody writes, restore into a new database, compare the row counts, point the service there and start the old image. Everything written since the backup is lost.

## Roll back

Decide within the first hour. Each write made in v2 after step 9 is lost on rollback, unless someone copies it over by hand.

1. Stop `zack-v2`, so no one writes there. Keep its database.
2. Redeploy the noted v1 deployment of `web`. If Railway no longer keeps that image, reconnect the repository at the commit noted in step 5.
3. Move the domain, CNAME and TXT record back.
4. Check that `/api/health` reports v1, then sign in.

v1's database was never written to, so no restore is needed. The dump is only for the case that the v1 volume itself is lost.

Keep v1 stopped, with its database and volume, for at least 30 days. Then take a last dump before anyone removes it. Delete `zack_v1_copy` after sign-off: it holds a full copy of the v1 data.
