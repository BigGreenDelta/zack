# Deploy Zack

How to run Zack for a team: one container and Postgres. For a first look on your own computer, `docker compose up` is enough; see the [README](../README.md).

## Deploy

One container plus Postgres. The [Dockerfile](../Dockerfile) builds the web app, API and MCP
server; migrations run at startup; `GET /api/health` is the health check; the server listens on
`PORT`. The image serves the CLI bundle and npm tarball at the paths listed in
`/cli/manifest.json`. Pass `--build-arg ZACK_GIT_SHA="$(git rev-parse HEAD)"` when
building from a Git worktree or a source export.

| Variable                                                 | Needed for                                                                                     |
| -------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| `DATABASE_URL`                                           | Postgres                                                                                       |
| `BETTER_AUTH_SECRET`, `BETTER_AUTH_URL`                  | Sessions; the URL is the public origin                                                         |
| `ZACK_ALLOWED_EMAILS` or `ZACK_ALLOWED_DOMAINS`          | Who may sign in, besides people the owner invites                                              |
| `SMTP_HOST`, `SMTP_FROM`                                 | Sign-in and invitation mails over SMTP; production needs this or Resend. See [Mail](#mail)     |
| `SMTP_PORT`, `SMTP_USER`, `SMTP_PASSWORD`                | SMTP port (default 587) and login                                                              |
| `SMTP_PASSWORD_FILE`                                     | Read the SMTP password from this file instead of `SMTP_PASSWORD`                               |
| `RESEND_API_KEY`, `RESEND_FROM`                          | The same mails through Resend; used only while `SMTP_HOST` is empty                            |
| `ANTHROPIC_API_KEY`                                      | Voice memos, transcript and Slack extraction, the Slack agent (optional); see `docs/ai.md`     |
| `ZACK_TRANSCRIBE_PROVIDER`                               | `mistral`, `openai`, or `cloudflare`. Defaults to the first configured provider in that order. |
| `MISTRAL_API_KEY`, `ZACK_MISTRAL_TRANSCRIBE_MODEL`       | Mistral transcription. Default model `voxtral-mini-transcribe-3-0`.                            |
| `OPENAI_API_KEY`, `ZACK_OPENAI_TRANSCRIBE_MODEL`         | OpenAI transcription. Default model `gpt-transcribe`.                                          |
| `CLOUDFLARE_ACCOUNT_ID`, `CLOUDFLARE_API_TOKEN`          | Cloudflare Workers AI transcription with `@cf/openai/whisper-large-v3-turbo`.                  |
| `SLACK_SIGNING_SECRET`, `SLACK_BOT_TOKEN`                | Slack agent (optional)                                                                         |
| `SLACK_TEAM_ID`, `SLACK_APP_ID`                          | Accept callbacks only from this workspace and app (recommended)                                |
| `VAPID_PUBLIC_KEY`, `VAPID_PRIVATE_KEY`, `VAPID_SUBJECT` | Web Push (optional). Use a `mailto:` contact URI for the subject.                              |
| `ZACK_RUNNER_WEBHOOKS`                                   | Trusted HTTPS webhook destinations and signing secret for hosted agents (optional).            |
| `ZACK_REQUEST_SECRET_KEY`                                | Optional base64-encoded 32-byte key for encrypted credential delivery.                         |
| `ZACK_CLI_DIST`                                          | Optional override for the directory containing the built CLI                                   |
| `ZACK_DOWNLOADS_URL`                                     | Public desktop release directory (optional)                                                    |
| `CLOCKIFY_API_KEY`, `CLOCKIFY_API_URL`                   | CLI fetch for a one-time migration. The regional API URL is optional.                          |
| `ZACK_DEFAULT_AREAS`                                     | Comma-separated areas enabled at first owner provisioning (optional, defaults to Wiki and agent execution) |
| `ZACK_TZ`                                                | Day boundaries for tasks and time reports, default `Europe/Berlin`                             |
| `ZACK_GOOGLE_API_BASE`                                   | Local runs only: send Google API calls to a fake (`bun scripts/fake-google.ts`)                |
| `ZACK_MEETING_REHEARSAL`                                 | Local runs only: `1` uses a scripted stand-in for the meeting model when no key is set         |

Zack compresses what it sends (Brotli or gzip), so the proxy in front does not have to.

Migrations set `jit = off` on Zack's database: Postgres otherwise spends 100 ms and more compiling a query that runs in 10. If the `DATABASE_URL` role does not own the database, run `ALTER DATABASE <name> SET jit = off` as its owner.

With your own Postgres, also set a lock timeout, as [compose.yml](../compose.yml) does: `ALTER DATABASE <name> SET lock_timeout = '60s'`. A write that waits that long for a lock then fails and can be repeated, instead of holding up every other write. Do not use `idle_in_transaction_session_timeout` for this: it ends the connection itself, which stops the Zack server process.

Run a single instance: live updates and the periodic clean-up run in-process. Put it behind a proxy that appends the caller's address to `X-Forwarded-For`; the pairing exchange limits each address by that entry, and a direct deployment relies only on its overall cap of 600 tries a minute.

## Mail

Zack mails sign-in codes and invitations over SMTP or through [Resend](https://resend.com). Setting `SMTP_HOST` turns SMTP on; when both are set, SMTP wins and Resend is not used, not even after an SMTP error.

```sh
SMTP_HOST=smtp.example.com
SMTP_PORT=587
SMTP_USER=zack@example.com
SMTP_PASSWORD_FILE=/run/secrets/smtp_password
SMTP_FROM="Zack <zack@example.com>"
```

- Port 465 uses TLS from the start. On any other port the server must offer STARTTLS: Zack neither logs in nor sends without encryption. Only a mail server on `localhost`, `127.x.x.x` or `::1` may go without.
- The server's certificate must be valid for `SMTP_HOST`. For a private certificate authority, mount its certificate and set `NODE_EXTRA_CA_CERTS` to the file.
- `SMTP_PASSWORD_FILE` wins over `SMTP_PASSWORD` and is read for every mail, so a new password needs no restart. The container runs as the user `node` (1000), who must be able to read it. Leave the user and password empty for a relay without a login.
- When a mail fails, the server log says why, without the password. A mail that takes longer than 10 seconds counts as failed.
- `ZACK_MAIL_LOG=1` has no effect while `SMTP_HOST` or `RESEND_API_KEY` is set.

## Web Push

Open **Einstellungen** (Settings) → **Benachrichtigungen** (Notifications) to enable push,
send a test to a device, or remove it. On iPhone and iPad, use Safari's **Zum Home-Bildschirm
hinzufügen** (Add to Home Screen) and open Zack from the Home Screen first.

Generate a VAPID key pair once with `(cd packages/core && bun run web-push generate-vapid-keys)`.
Set the three Web Push variables from the table above and restart Zack. Keep the private key
server-side and keep the same pair across deploys. After rotating the pair,
turn push off and back on for each device.


## Version

Zack has one version, the `version` field of the package manifest at the repository root: see it in the web app (settings and account menu, click to copy), `zack --version`, `zack doctor` or `GET /api/health`.
Release with `bun run release <patch|minor|major>`: it bumps the CLI, client and desktop crate and adds a dated [CHANGELOG](../CHANGELOG.md) section. It does not tag, push or publish; `bun run test` fails if any version disagrees.
Then commit and merge to main, and tag the merged commit as described in [Releasing a desktop version](maintainers/publishing.md#releasing-a-desktop-version).
