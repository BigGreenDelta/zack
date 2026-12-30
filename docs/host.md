# Host Zack for a team

On the server you need:

- Linux, Git and Docker with Compose. Check with `docker compose version`
- a domain whose DNS entry points to it
- ports 80 and 443, free and open in the firewall
- port 3000, free on the server itself. Nothing outside reaches it

Email is optional. For a second device, use [GitHub](#sign-in-with-github) or a [link from the server](#email).

## Start

**On the server:**

```sh
git clone --depth 1 https://github.com/duozokker/zack
zack/deploy/up.sh zack.example.com
```

If port 3000 is taken, choose another one before the first start:

```sh
ZACK_PORT=3100 zack/deploy/up.sh zack.example.com
```

If `up.sh` already ran, change `ZACK_PORT` in `zack/deploy/.env` and run `up.sh` again. The address people open stays the same.

The first start writes `deploy/.env` with fresh secrets and starts Zack, its Postgres, and Caddy, which gets the certificate. On a server with 4 GB of memory or more it also starts two containers with which agents [search the web](#web-access). The last line it prints is a link. Whoever uses it first is the owner. It works once, for an hour. `up.sh` prints a new one as long as nobody is there.

**On your own computer:**

1. Open the link, type your name and email, and you are the owner. Keep the link to yourself.
2. The page that opens next has a line that installs Zack. If you already have it, click **Connect Zack to this server** instead, then **Sign in** in Zack.
3. Approve once in the browser. The app and the agents on this computer are connected.
4. Restart the agents that were already running.

Run one Zack server only, not several side by side.

## Invite people

1. Open `/people` on your server. Only owners can invite.
2. Type a name, choose **Member** or another role, and click **Create link**.
3. Copy the link while it is shown, because Zack shows it only once. It works once, for 7 days. Whoever has it gets in, so send it in private. If you also typed an address and [email](#email) is set up, Zack sends it there too.
4. On their own computer, your colleague opens it and types their email. Then the page that installs or connects Zack opens for them, as it did for you.
5. To try it, tell your agent: "Ask Ben in Zack whether we can deploy today." The question is in Ben's inbox.

| Role | |
| --- | --- |
| Member | Reads and changes the shared issues, projects and wiki pages |
| Admin | Also connects Slack, GitHub and other services, sees everybody's hours, and turns off parts of Zack that nobody needs |
| Owner | Also decides who is here |

An owner removes somebody on the same page. That ends their sign-ins and the access of their agents, for good. What they shared stays. What only they could see stays closed, also when you invite them again.

## Who may do what

| | |
| --- | --- |
| Read a question to Ben | Ben, whoever asked, and the agents and owners of these two. If it belongs to an issue you cannot see, its text is hidden |
| Answer it | Only Ben |
| Read an issue | Everybody. A private one: only the person who made it, or whose agent did |
| Change a shared issue | Every person. An agent changes its own work and that of its owner. Anything else it sends in as a suggestion |
| Release a key | Only the people ticked as approvers for its collection. Never an agent. A collection can ask for [two people](keys.md#two-people-have-to-say-yes) |
| Reach a computer | Only the person it belongs to, and their agents if that person [allowed it there](computers.md#let-an-agent-work-there) |

A collection is a group of keys. Your role does not count here: not even an owner may release a key without the tick. At first only the person who made the collection has it. They can tick others at `/keys` on your server.

Somebody outside your team never gets an account. They see [one question](OUTSIDE.md), a page you wrote for them, or [show you their screen](customer.md), each behind a link that ends.

## Sign in with GitHub

You can let active members of one GitHub organization join Zack. Invitations still work. The GitHub App for repositories has a different job and needs no changes.

### Register an OAuth app

1. In GitHub, open [Developer settings](https://github.com/settings/developers), then `OAuth Apps` and `New OAuth App`. For the first app choose `Register a new application`.
2. Give the app a name people will recognize. For the homepage enter the public address of Zack, for example `https://zack.example.com`.
3. For the authorization callback enter `https://zack.example.com/login/github/callback` with your own domain. Keep expiring tokens enabled. Leave the device flow off. The Zack app and command use the same browser page.
4. Choose `Register application`. Copy the client ID and choose `Generate a new client secret`.

### Allow one organization

1. Give the Zack server `ZACK_GITHUB_CLIENT_ID` and `ZACK_GITHUB_CLIENT_SECRET` in its environment and restart it. With Compose, use the environment of the `zack` service and run `deploy/up.sh` again.
2. As a Zack owner, open `/login/github`, enter the organization's GitHub name and save. Check the spelling. Every active member of that organization can now join. Clearing or changing the organization disconnects existing GitHub sign-ins.
3. Choose `Connect GitHub`. GitHub asks for [read access](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/scopes-for-oauth-apps) to membership (`read:org`) and email addresses (`user:email`). No repository permission is needed.
4. If GitHub restricts app access, request access beside the organization. An organization owner opens its `Settings`, then `Third-party Access`, `OAuth app policy`, reviews the request and chooses [Grant access](https://docs.github.com/en/organizations/managing-oauth-access-to-your-organizations-data/approving-oauth-apps-for-your-organization). Then try again.

Zack follows a renamed organization by its numeric ID. If GitHub refuses access or is unreachable, use `zack-server --sign-in-link` with an owner's verified email address to let them back in. Before the next check, correct the organization or disconnect your account if you can. Otherwise that check may end the new session.

### What happens when people sign in

Private membership counts. A pending invitation does not. On first sign-in a verified GitHub address can match an existing member. A new person joins as a member. Owners and admins must sign in another way first and connect from their own settings. After that, a change of GitHub name or address makes no difference.

On the home page open your name and choose `Sign in with GitHub` to connect or disconnect. Check how you will get back in before disconnecting. If GitHub sign-in created your account, you cannot disconnect yourself, even with a verified email address. Zack needs the connection to check your membership. The owner sees the linked people and the latest check at `/login/github`.

Zack checks membership on sign-in and about hourly. If a member leaves or revokes access, Zack ends their sessions and their agents' connections. Their work and account stay. They can sign in again through GitHub once access is restored. A timeout or outage postpones the check and leaves open sessions alone. If GitHub refuses to renew a token or the token loses membership access, Zack keeps sessions open until 24 hours after the last successful check. If that check was already more than a day ago, for example after restoring a backup, a rejected renewal ends sessions immediately. Members who never connected GitHub keep using their links and codes.

An owner can disconnect one person at `/login/github`. Disconnecting a person, changing the organization or clearing it stops the affected checks and leaves open sessions signed in. The owner who changes or clears the organization can sign in again with a code or link. This does not restore access to other people who joined through GitHub and were then refused. An owner can disconnect one of them to allow sign-in by code or link again. Disconnecting discards the token here. To revoke permission at GitHub, remove the OAuth app from your authorized apps.

After disconnection, sign in another way and connect GitHub in settings. If you have no verified address, you can return with the same GitHub account once it has active membership again. After removal, an owner can disconnect the old GitHub ID so a newly invited person can connect it. The old Zack account stays closed.

A failed membership check does not stop morning mail or Slack messages and replies. Remove the person from the team to end all access.

## Email

Zack can send sign-in codes, invitations and the morning mail through your mail server or [Resend](https://resend.com).

For your own mail server, put its settings in `deploy/.env` and run `up.sh` again. For example:

```sh
SMTP_HOST=smtp.example.com
SMTP_PORT=587
SMTP_SECURITY=starttls
SMTP_FROM='Zack <zack@example.com>'
```

If the server needs a login, also give Zack both `SMTP_USER` and `SMTP_PASSWORD` in its environment. In `deploy/.env`, put the password in single quotes so Docker Compose leaves characters like `$` alone. Leave both settings empty for a relay that needs no login.

The default port is 587. Zack requires STARTTLS unless the port is 465 or you set `SMTP_SECURITY=tls`. If your server starts with TLS, use port 465 and `SMTP_SECURITY=tls`. Zack always checks the certificate and sends nothing over an unencrypted connection.

For Resend, leave all the SMTP settings empty and set `RESEND_API_KEY` and `RESEND_FROM`. With `SMTP_HOST` set, Zack only tries that server. Incomplete SMTP settings stop the server at startup.

To try it, run this in `zack/deploy` with your own address:

```sh
docker compose exec zack zack-server --test-mail ben@example.com
```

It says whether the mail server accepted the message. Check your inbox too. The test gives nobody access.

Without email or GitHub, people need a new link after 30 days or on a second device. In `zack/deploy`:

```sh
docker compose exec zack zack-server --sign-in-link ben@example.com
```

It works once, for an hour.

## Back up

```sh
zack/deploy/backup.sh
```

It makes a new private folder in your home folder and prints its path when the backup is complete and was read once. If a step fails, it stops, removes the folder and prints no path. For another place: `backup.sh /mnt/backups`.

The folder holds the database, `deploy/.env`, and which version of Zack was running. Leave both files as they are, because `restore.sh` takes no changed backup. The database is useless without `.env`. Together they open every stored key, so copy the folder to another machine and keep it as safe as the keys themselves.

## Update

```sh
cd zack
deploy/backup.sh && git pull && deploy/up.sh
```

`up.sh` prints the version that runs now. The database changes itself at the start, and an older Zack does not start with a newer database.

Now look: open the app, open an issue, let an agent ask you something. If something is wrong, go back.

## Go back

In `zack`, with the folder that `backup.sh` printed before the update:

```sh
deploy/restore.sh --replace ~/zack-backup-2026-12-28-DCoIol
```

This first checks the backup and everything else it needs. If something is missing or damaged, it changes nothing. Then it stops Zack, so that nobody writes something that would be lost, saves what is there now into a second folder, and replaces it. It starts the version that made the backup, not the newest one, and prints that version and the second folder.

If it fails after that:

- **The data is not back yet:** it tries to bring back the Zack from before. If that fails too, it prints the second folder and the command to try again.
- **The data is back, but Zack does not start:** it keeps the data and prints the command to start Zack again.

What was written after the backup is only in the second folder. Every app then loads its data again.

This Zack now stays on its old version, also when you run `up.sh`. To take updates again, remove the line `ZACK_IMAGE=` from `deploy/.env`.

## Move to another machine

**On the old one,** stop Zack, so that nobody writes something that stays behind. The database goes on for the backup:

```sh
cd zack/deploy
docker compose stop zack caddy
./backup.sh
```

**On the new one,** with that folder copied to it:

```sh
git clone --depth 1 https://github.com/duozokker/zack
zack/deploy/restore.sh ~/zack-backup-2026-12-28-DCoIol
```

It writes all of the backup or nothing, starts the version that made it, and prints that version. Without `--replace` it never touches a Zack that is already there.

The domain can still point to the old machine. In `zack/deploy`, `docker compose ps` shows whether Zack is healthy. Then change the DNS entry. Caddy gets the certificate when the domain arrives, and every app loads its data again. If the new one does not work, `up.sh` on the old one brings everything back.

## Stop or delete

In `zack/deploy`, `docker compose stop` stops Zack, and `up.sh` starts it again.

`docker compose down --volumes` deletes it with everything in it. The program on your computer leaves with `zack disconnect` and [these steps](use.md#remove-zack).

## Check the image

Every image is signed by the workflow that built it. With the [GitHub command line](https://cli.github.com):

```sh
gh attestation verify oci://ghcr.io/duozokker/zack:latest --repo duozokker/zack
```

The licenses of everything in it are in the image, as `/app/THIRD_PARTY_LICENSES.txt`.

## Change the vault key

Everybody has to sign in again afterwards, and every computer has to run `zack connect` again.

1. Run `deploy/backup.sh`.
2. In `deploy/.env`, copy the old value to a new line `ZACK_PREVIOUS_REQUEST_SECRET_KEY=`, set a new `ZACK_REQUEST_SECRET_KEY` (`openssl rand -base64 32`), and add `ZACK_KEY_EPOCH=2`. Raise that number by one each time.
3. Run `./up.sh` in `deploy`, then `docker compose exec zack zack-server --rewrap-root`. It prints how many values it changed.
4. Remove `ZACK_PREVIOUS_REQUEST_SECRET_KEY` and run `./up.sh` again. Keep the epoch.
5. Run `./backup.sh` again. The earlier backup still opens with the old key, so delete it if that key has leaked.

## Web access

Agents can search the web and read public pages through Zack, without an account at a search service. `up.sh` turns this on where Docker has 3.5 GB of memory or more, and says so. It starts two more containers: [Sonde](https://github.com/duozokker/sonde), which reads pages, and [SearXNG](https://github.com/searxng/searxng), which asks public search engines. Nothing outside reaches them, and they do not reach the database. In a small measurement they used about 100 MB at rest and 140 MB after a few searches. They stop at 1.5 GB.

- **Turn it off:** empty `ZACK_WEB_URL=` in `deploy/.env` and run `up.sh` again.
- **Turn it on,** also on a smaller server: `ZACK_WEB_URL=http://web:7317`, and run `up.sh` again.
- **Use a Sonde you already have:** put its address into `ZACK_WEB_URL` and its token into `ZACK_WEB_TOKEN`. Keep it out of the network of your database, and do not start it with `SONDE_ALLOW_PRIVATE_EGRESS=1`. Agents could then read what is only inside.

What an agent searches for goes to public search engines, and a site sees the address of your server. Zack logs who searched or read, and the host of the page, but neither the question nor the full address.

### A browser for agents

Some pages build their text only in a browser, or want a click. This is off until you set `ZACK_WEB_BROWSER=1` in `deploy/.env` and run `up.sh` again. The server should have 8 GB of memory: the image takes 1.5 GB on the disk, and the browser up to 2 GB of memory. To turn it off, empty the line and run `up.sh` again.

- The browser runs on your server. Nobody is signed in there, and it reaches only the public web.
- An agent can click and type in it. An agent for which you chose **Require my approval** gets none, because it could send a form without you.
- You see each open one at the top of `/agents`, with whose it is and what it showed last. **Stop** ends it. By itself it ends after 15 minutes without use, and after an hour at the latest. An agent has two at most, the server four.
- A page can lead to an unusual port of a public address. Your own network stays closed to it.

### If a site turns your server away

Some sites do, or need a full browser. The agent is told so. A proxy (`SONDE_FALLBACK_PROXY`) or a key for Brave search (`SONDE_BRAVE_API_KEY`) can help.

## Settings

Port, mail, Slack, web access and everything else: [Settings of the server](settings.md).

To use your own Postgres or another platform, [run the image yourself](DEPLOY.md).
