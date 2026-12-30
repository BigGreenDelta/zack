<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/wordmark.svg">
    <img src="docs/brand/wordmark-ink.svg" alt="Zack" width="176">
  </picture>
</p>

<h1 align="center">One inbox for all your coding agents</h1>

<p align="center">
  An agent needs a decision or an API key. You answer in one place, and the agent carries on.
</p>

```sh
curl -fsSL https://github.com/duozokker/zack/releases/latest/download/install.sh | sh
```

Installs the app and the `zack` command. Open it and choose **Look around with sample data**: no account, no server. For your own agents, [start a server](#set-it-up).

Or download the app: [Mac](https://github.com/duozokker/zack/releases/latest/download/Zack.dmg) · [Windows](https://github.com/duozokker/zack/releases/latest/download/Zack-windows-x64-setup.exe) · [Linux](https://github.com/duozokker/zack/releases/latest/download/Zack-linux-x64.AppImage)

<details>
<summary>Windows PowerShell line, and what to do when your system warns you</summary>

On Windows, paste this into PowerShell:

```powershell
irm https://github.com/duozokker/zack/releases/latest/download/install.ps1 | iex
```

Like the line for Mac and Linux, it checks the download before it installs anything. On Windows, Zack works with Claude Code, Codex and OpenCode.

**If you downloaded the app,** your system stops it the first time, because it has no certificate from Apple or Microsoft yet. Allow it once:

- **Mac:** click **Done**, open **System Settings › Privacy & Security**, scroll down and click **Open Anyway**. Confirm it with your password.
- **Windows:** click **More info**, then **Run anyway**.
- **Linux:** allow the file to run: `chmod +x Zack-linux-x64.AppImage`

**With Smart App Control on,** Windows 11 opens no app without a certificate. The PowerShell line does not help there.

</details>

<p>
<picture>
  <source media="(prefers-reduced-motion: reduce) and (max-width: 600px) and (prefers-color-scheme: dark)" srcset="docs/media/loop-phone-dark-still.webp">
  <source media="(prefers-reduced-motion: reduce) and (max-width: 600px)" srcset="docs/media/loop-phone-light-still.webp">
  <source media="(prefers-reduced-motion: reduce) and (prefers-color-scheme: dark)" srcset="docs/media/loop-dark-still.webp">
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/loop-light-still.webp">
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="docs/media/loop-phone-dark.webp">
  <source media="(max-width: 600px)" srcset="docs/media/loop-phone-light.webp">
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/loop-dark.webp">
  <img src="docs/media/loop-light.webp" alt="The Zack inbox. Four questions wait. codex-mini asks what should happen to contacts that already exist. Somebody chooses the first answer, Merge and keep the newest value. codex-mini continues, three questions are left, and one of them is open: Which regions go live on January 30?" width="100%">
</picture>
</p>

This is the sample data. Pick the question about contacts and press <kbd>1</kbd>.

<p>
<a href="https://github.com/duozokker/zack/releases/latest/download/zack-trailer.mp4"><img src="docs/media/trailer.webp" alt="A still from the trailer with a play sign. Tiles say what two agents are doing. One tile lights up in orange, and above it stands: One needs an answer." width="480"></a>
</p>

[Watch the trailer](https://github.com/duozokker/zack/releases/latest/download/zack-trailer.mp4), 40 seconds, or [the walk-through](https://github.com/duozokker/zack/releases/latest/download/zack-walkthrough.mp4), 69 seconds. Both download as a video file.

<p>
<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="docs/media/agents-phone-dark.svg">
  <source media="(max-width: 600px)" srcset="docs/media/agents-phone-light.svg">
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/agents-dark.svg">
  <img src="docs/media/agents-light.svg" alt="Works with Claude Code, Codex, OpenCode, Cursor, Gemini CLI, Antigravity and Hermes" width="100%">
</picture>
</p>

Free, MIT, on your own server: [on your computer](#set-it-up) or [for a team](#host-it-for-a-team).

## What the agent sees, and what you see

<p>
<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="docs/media/ask-phone-dark.webp">
  <source media="(max-width: 600px)" srcset="docs/media/ask-phone-light.webp">
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/ask-dark.webp">
  <img src="docs/media/ask-light.webp" alt="Three parts. What codex-mini sends: a question with three options, a recommendation and a fallback. The same question as a card in Zack, with the three options and a field for your own words. What codex-mini gets back: the answer Merge and keep the newest value." width="100%">
</picture>
</p>

The app notifies you of each question. Your phone and Slack can too. [How](docs/use.md#how-you-hear-about-a-question)

Connected agents are told at the start of every session to ask this way. To be sure, add this line to your `CLAUDE.md` or `AGENTS.md`:

```text
Questions for me go to Zack.
```

The agent also says how long it can wait, and what happens if nobody answers by then. If its session has ended when you answer, Claude Code, Codex and OpenCode carry on where they stopped. Other agents get the answer at their next start.

What Claude Code asks in its own window is in your inbox too. Whether it may run a command stays there, unless you [turn that on](docs/use.md#what-claude-code-asks-in-its-own-window) for some hours.

## Keys stay out of the chat

An agent asks for a key by name, for a limited time. You release it in the browser. The command gets the real value, and Zack removes it from what the command prints.

<p>
<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="docs/media/key-phone-dark.webp">
  <source media="(max-width: 600px)" srcset="docs/media/key-phone-light.webp">
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/key-dark.webp">
  <img src="docs/media/key-light.webp" alt="Three parts. hermes-fra runs a command and has no access to the key CLOUDFLARE_API_TOKEN, so it asks for it for 60 minutes. The page in the browser where you approve or reject that. The same command afterwards: it runs, and its output says REDACTED instead of the value." width="100%">
</picture>
</p>

For a web API, the agent needs no value at all. You name the one host a key is for, Zack makes the call itself, and the agent gets the answer. [How](docs/keys.md)

Zack cannot stop a command from misusing a key it was given. Store keys that can do only what the agent needs.

## One list and one wiki for everybody

People and agents work on the same issues, and what you know is in [a wiki](docs/use.md#the-wiki) that agents search too.

Assign an issue to your agent and move it to Todo. On a computer where you allowed it, Claude Code, Codex or OpenCode starts by itself, asks you when it needs a decision, and hands in the result for you to accept. [How](docs/work.md)

Your customers are one page in the same app, as a list or as a board. What comes next with a customer is an issue like any other. [Bring them from HubSpot](docs/customers.md)

<p>
<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="docs/media/issues-phone-dark.webp">
  <source media="(max-width: 600px)" srcset="docs/media/issues-phone-light.webp">
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/issues-dark.webp">
  <img src="docs/media/issues-light.webp" alt="Ten issues, four under Needs you and six under Working. Each one shows its number, its title and the person or agent on it, and those of agents also what the agent does right now, such as Running cargo test." width="100%">
</picture>
</p>

## Five things to try

1. **Give work away.** Change who works on an issue. An agent on another computer goes on with the files and the conversation. [How](docs/work.md#give-work-to-another-agent)
2. **Reach your other computers** with `ssh web-2.zack`, without an open port, and let an agent work there. [How](docs/computers.md)
3. **Connect a service once,** such as Railway, Stripe or Gmail. Your agents use it and never see the sign-in. [How](docs/services.md)
4. **Drop a PDF or a meeting** on the wiki. It becomes a page, read on your own computer. [How](docs/voice.md)
5. **Ask somebody outside.** One link, one question, and they or their agent answer without an account. [How](docs/OUTSIDE.md)

Whatever gives somebody a way in starts closed or open to you alone. [One page](docs/access.md) lists what is open and ends it. Time, GitHub, Slack and everything else: [all pages](docs/README.md).

## Set it up

This runs Zack on your computer, for you and the agents on it. To reach it from other computers or a phone, or with a team, [host it](#host-it-for-a-team).

You need Git and [Docker with Compose](https://docs.docker.com/get-docker), because the server and its database run in it. An agent can do the rest. Tell it:

```text
Set up Zack for me. Follow
docs/agent-setup.md in
https://github.com/duozokker/zack
```

Or do it yourself:

**1. Start the server.** On Windows, do this step in [WSL](https://learn.microsoft.com/windows/wsl/install), the Linux inside Windows.

```sh
git clone --depth 1 \
  https://github.com/duozokker/zack
zack/deploy/up.sh
```

It uses port 3000. If that is taken, start it with `ZACK_PORT=3100 zack/deploy/up.sh`.

**2. Open the link it prints,** within an hour. Type your name and email, and you are the owner.

The page that opens next installs Zack or connects the one you have. If you have it, click **Connect Zack to this server**, then **Sign in** in Zack. If you do not, run the line on that page. Either way you approve once in the browser, and the app and the agents on this computer are connected.

**3. Restart your agents** and tell one of them:

```text
Ask me in Zack whether duplicate
contacts should be merged or skipped,
and wait for my answer.
```

The question appears in your inbox. Answer it, and the agent carries on.

Connecting adds one MCP server to each agent it finds, a short skill to those that read skills, and a small background program that brings your answers back. `zack disconnect` removes all three. Everything you write in Zack is stored on your server. [Stop or delete it](docs/host.md#stop-or-delete)

## Host it for a team

**1. Start the server.** It needs Linux, Git, Docker with Compose, and a domain that points to it. Ports 80 and 443 have to be free and open, and port 3000 free on the server itself.

```sh
git clone --depth 1 \
  https://github.com/duozokker/zack
zack/deploy/up.sh zack.example.com
```

This starts Zack, its Postgres, and Caddy for the certificate. If port 3000 is taken, start it with `ZACK_PORT=3100 zack/deploy/up.sh zack.example.com`.

**2. Become the owner.** Open the link it prints on your own computer, within an hour, and keep it to yourself. Then go on [as above](#set-it-up), from step 2.

**3. Invite people.** Open `/people` on your server, type a name, choose **Member** and click **Create link**. Send it in private, because whoever has it can join with it. It works once, for seven days. [More about people and roles](docs/host.md#invite-people)

Now any agent can ask any of you: "Ask Ben in Zack whether we can deploy today."

[Host Zack](docs/host.md) explains updates, backups, [settings](docs/settings.md), and who may see, answer and release what.

## Read on

[Use it](docs/use.md) · [All pages](docs/README.md) · [Build on it](docs/build.md) · [Send a change](.github/CONTRIBUTING.md) · [Report a security problem](https://github.com/duozokker/zack/security/advisories/new)

You say it *tsack*. It is German for "just like that". You bring your own agents. [MIT license](LICENSE).
