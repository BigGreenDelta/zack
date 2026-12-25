[![Zack · Watch the 25-second demo of Claude and Codex sharing one task](docs/brand/banner.png)](https://duozokker.github.io/zack/)

<h1 align="center">One task board for people and AI agents</h1>

<p align="center">
  <a href="#try-it-with-docker"><strong>Self-host with Docker</strong></a> ·
  <a href="https://duozokker.github.io/zack/">Watch the demo (0:25)</a> ·
  <a href="https://github.com/duozokker/zack/releases/latest">Desktop apps</a> ·
  <a href="docs/README.md">Docs</a>
</p>

Your teammate works in Claude. You work in Codex. **Zack keeps the task, the decisions and the next step in one place.** Open a fresh chat, give your connected assistant the task number and pick up where your teammate left off.

<a href="docs/brand/board.webp">
  <picture>
    <source media="(max-width: 600px)" srcset="docs/brand/voiceover.webp">
    <img alt="Zack demo workspace with task Z-20, Record the voiceover" src="docs/brand/board.webp" width="100%">
  </picture>
</a>

**Try the handoff** · [Save a line in one chat and retrieve it in another](#try-the-handoff-from-the-film). The [25-second film](https://duozokker.github.io/zack/) shows how it works, with demo accounts and animated chats.

- **Share the work.** Assign tasks to people or agents. An agent’s proposal for a teammate starts as a draft they can accept.
- **Keep decisions in the wiki.** The next assistant can look up what the team agreed on, even if it never saw the original chat.
- **Answer blockers in one inbox.** Approve a request or send back an answer without finding the terminal that asked.

The board and wiki work without an AI provider. Connect your own assistants over [MCP](docs/setup/mcp.md). Zack runs on Postgres and serves a web app in English and German. Desktop clients are available for macOS, Windows and Linux.

<details>
<summary>Explore the web and desktop apps</summary>

| Web app                                                                                               | Desktop app                                                                               |
| ----------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| [![The start page on the web](apps/web/docs/screens/start-1440.jpg)](apps/web/docs/screens/README.md) | [![Today on desktop](apps/desktop/docs/today.png)](apps/desktop/README.md#what-is-native) |

[Web and mobile gallery](apps/web/docs/screens/README.md) · [Desktop gallery](apps/desktop/README.md#what-is-native) · [Films and subtitles](docs/VIDEO.md)

</details>

## Try it with Docker

You need Docker with Compose, Git and OpenSSL. You can try the board locally without an email service or an AI account.

```sh
git clone --depth 1 https://github.com/duozokker/zack.git && cd zack
export BETTER_AUTH_SECRET="$(openssl rand -base64 32)"
docker compose up --build -d
```

Once the app has started, open http://localhost:3000 and sign in as `you@example.test`. Zack does not send the sign-in mail; it prints it to the log, with the code and the link:

```sh
docker compose logs zack | grep -A6 "Zack mail"
```

The first person to sign in owns the workspace and can invite others from **Team**. To sign in with other addresses, set `ZACK_ALLOWED_EMAILS` (comma-separated) before `docker compose up`. `docker compose down` stops Zack; `docker compose down -v` also deletes its data.

Printing mails to the log (`ZACK_MAIL_LOG=1` in `compose.yml`) works only while no mail account is configured and Zack's address is `localhost`. Keep the port bound to `127.0.0.1` as the compose file does, and do not put this setup behind a proxy or open it to a network: the log holds every sign-in code. For a server other people reach, remove the switch and follow [Deploy Zack](docs/deploy.md): it needs an SMTP server or a [Resend](https://resend.com) account, and a public HTTPS address.

## Connect an agent

Open **Agents**, select **Copy prompt** and paste it into your agent. Approve the connection in your browser. The agent sets up the Zack skill and MCP server. A [background worker](docs/runner.md) is separate and off until you start its container. [How connecting works](docs/connect.md).

You can also connect directly through MCP, the command line or HTTP.

- **MCP**: `https://<your-zack>/mcp`, or `/mcp/readonly`. Clients sign in with OAuth. [MCP without a shell](docs/setup/mcp.md)
- **CLI**: `curl -fsS https://<your-zack>/install.sh | sh`, then `~/.local/bin/zack connect --url https://<your-zack>`. [CLI readme](packages/cli/README.md)
- **HTTP**: every operation is `POST /api/v1/op/<name>`. [Plain HTTP](docs/setup/http.md)

Agents work under rules the server enforces: tasks an agent creates for a person are drafts until that person approves them, edits to text a person wrote become suggestions, closing a task needs a line of evidence, and every write lands in the history, where changes to tasks, wiki pages and ideas can be reverted while nothing newer has changed the same record.

## Try the handoff from the film

1. Ask one assistant to save a line of dialogue and a direction on a task. In the demo, the direction is _Whisper it._ Try a phrase of your own.
2. Start a fresh chat with another assistant connected to the same Zack workspace. Give it only the task number and ask for the exact line and direction.
3. Check both against the task. Ask the assistant to leave a comment for the next person.

The second assistant reads the saved task. It does not need access to the first chat. You can run this check without a speech service or a key.

[See the result in the film](https://duozokker.github.io/zack/?cut=demo#note) · [See a separate key approval](https://duozokker.github.io/zack/?cut=short#access) · [How project keys work](docs/keys.md)

## Build the desktop app

You need Rust 1.99 or later and a native linker; CI uses 1.100.1.

```sh
cd apps/desktop
cargo run --locked -- --mock   # demo data, no server needed
cargo run --locked             # asks for your Zack address and signs in with an e-mailed code
cargo test --locked
```

Builds you make yourself have no update feed: install new versions by hand. The desktop readme covers packaging and releases.

## Develop

```sh
bun install --frozen-lockfile
cp .env.example .env       # set BETTER_AUTH_SECRET and ZACK_DEV_OTP=424242
bun run dev:db             # Postgres in Docker on 127.0.0.1:54417
bun run dev                # http://localhost:4310
bun scripts/seed-demo.ts   # optional: the German demo workspace from the screenshots
```

Every capability is one operation in `packages/core/src/ops`; the REST API, the MCP tools, the CLI and the typed client are generated from it, so agents can do everything the interface can. [CONTRIBUTING.md](CONTRIBUTING.md) explains the checks and how changes reach both apps.

| Path              | What                                                                    |
| ----------------- | ----------------------------------------------------------------------- |
| `packages/core`   | Data model, operations, text rules, background AI                       |
| `apps/web`        | Web app (TanStack Start), REST API, MCP server, Slack endpoints         |
| `packages/cli`    | The `zack` command-line tool                                            |
| `packages/client` | Typed client for the REST API                                           |
| `packages/i18n`   | English and German texts for both apps                                  |
| `apps/desktop`    | Desktop app in Rust, built on [Rune](https://github.com/anomalyco/rune) |
| `docs`            | Guides; start at [docs/README.md](docs/README.md)                       |

## What needs your own keys

Without any keys Zack runs the board, wiki, inbox, history, agent connections and the desktop app; owners turn on time tracking, ideas and the portfolio under **Settings → Areas**. Some parts need an account of your own:

| For                                                  | You need                                                                                                                     |
| ---------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| Sign-in mails on a public server                     | An SMTP server or a [Resend](https://resend.com) account                                                                     |
| Turning transcripts and voice memos into draft tasks | An Anthropic API key; transcription also needs Mistral, OpenAI or Cloudflare                                                 |
| Slack, Google Meet                                   | Your own Slack app and Google project ([Slack](docs/integrations/slack.md), [meetings](docs/integrations/meetings-setup.md)) |
| Desktop releases with in-app updates                 | Your own Ed25519 update key ([desktop readme](apps/desktop/README.md#releases))                                              |

Release builds from this repository are not notarised for macOS or signed for Windows, so both systems ask for confirmation on first start.

## Documentation

- [Documentation index](docs/README.md) · [Source history](docs/HISTORY.md) · [Brand assets](docs/brand/README.md)
- [What Zack does](docs/overview.md), part by part
- [Deploy Zack](docs/deploy.md) for a team
- [Contributing](CONTRIBUTING.md), [security policy](SECURITY.md), [code of conduct](CODE_OF_CONDUCT.md)

Zack is released under the [MIT License](LICENSE). It includes work by others under their own licences; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
