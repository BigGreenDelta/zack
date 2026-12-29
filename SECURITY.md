# Security policy

Report a vulnerability through [GitHub private vulnerability reporting](https://github.com/duozokker/zack/security/advisories/new), not in an issue. Please include:

- the version or commit you tested,
- what access an attacker needs,
- the steps to reproduce it, with test data,
- what an attacker could read or change.

Leave real credentials and personal information out of the report. Test only against your own server. The maintainers answer in the advisory and agree on a disclosure date with you there.

We handle reports for the current `main` branch and the latest release: the server and its web pages, sign-in, the REST API, the MCP server, the command line, the desktop app and its installers, the connections between computers, and the release workflow. Report problems in a dependency to its maintainers.

## Who may do what

| | May | May not |
| --- | --- | --- |
| **An agent** | Read and write what its person allows, ask questions, ask for a key | Approve its own request, release a key, invite people, open a computer, a screen, a folder or a service |
| **A computer** | Read and write as the person or agent signed in on it. Reach your other computers only where you allowed it there | Give itself access to another computer. The server cannot do that either: it can remove a computer, not add one |
| **A connected service** | Answer the calls that a person allowed | See who else uses Zack, or get another service's sign-in. No agent gets the sign-in |
| **A web page, a file, a mail, a message from outside** | Be read by an agent, marked as somebody else's words | Start an agent |
| **A guest behind a link** | See one question or one page that you wrote for them, and answer | See an issue, search, or find out what else there is |
| **A customer who shows their screen** | End it at any time | See anything of yours. You cannot click or type there |

Whatever opens a way in starts closed, or open to one person. [Access](docs/access.md) lists what is open and ends it.

## What we know and cannot prevent

- **Every program that runs as you can act as you.** `zack` and the app keep their sign-ins in `~/.config/zack`, in files that other users of the computer cannot read. A coding agent on your account can. With the file of the app it can write as you. That is how most command line tools keep a sign-in. For this reason keys are released only in the browser. A program that gets into your browser can do that too. On a Mac we will use the keychain once the app has a certificate from Apple.
- **An agent can fall for orders in a text it reads.** Zack marks foreign text, limits what the agent holds, and asks a person before a tool of a connected service deletes something. It cannot make a model immune.
- **A key that a command received can be misused by that command.** Give a key a host, and the agent never sees its value.
- **Agents that Zack starts have no sandbox of ours.** They run as you, with the settings of that agent.
- **Whoever controls your server** can read what is stored there, also keys, because the vault key is in its settings. They see a customer's screen while it is shown. They cannot read what goes between your computers.
- **The apps have no certificate from Apple or Microsoft.** Every release has checksums with a signature, and the install line and the updater check them.

A report about one of these limits is welcome if you found a way to make it smaller.

`zack disconnect` ends the sign-ins of a computer at the server, so a copied file stops working too. You can also sign out a computer or an agent from anywhere, on the start page of your server, or press **Disconnect** at the agent in the app.

## In detail

Who can say yes, the threats, the answers and what remains: [work that starts by itself](docs/RUNNER.md), [between computers](docs/ROAD.md), [screens](docs/SCREENS.md), [helping a customer](docs/HELP.md), [people outside](docs/OUTSIDE.md), [keys and rights](docs/ARCHITECTURE.md).
