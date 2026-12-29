# Services and the web

Sign in to a service once, and your agents use it through Zack. No agent sees the sign-in or a key.

## Connect a service

1. An owner or admin opens **Access** in the browser, at `/access` on your server, and chooses the service: Railway, Vercel, Stripe, Context7 or Gmail. Under **Another service** you can enter the address of any service that speaks MCP. Only enter one you trust.
2. Press **Allow** at the service. Context7 needs no sign-in, and some services take a key instead.
3. Choose who may use it: **Only me and my agents**, or **Everyone here**. Later you can give it to a role or to one person.

Then ask your agent: "Look up in Railway why the last deployment failed."

## What an agent may do there

| | |
| --- | --- |
| **May look** | Only tools that the service marks as reading |
| **May change things** | Also the others. If a tool could delete something, a person says yes to that one call, with its name and values in plain sight |
| **May only ask for it** | It learns that the service is there, and asks you |

Tools whose names speak of secrets are switched off at first. If a service changes a tool, a person looks at it before anybody uses it again.

What a service answers is somebody else's text. Zack marks it for the agent, but an agent can still fall for it.

## Gmail

Google has to know your server once. An owner or admin opens `/google` on your server and follows the steps there. After that everybody signs in to their own mailbox. An agent reads only the mail of its own person and cannot send, change or delete anything.

With Google Workspace, choose the audience **Internal**. While Google shows the entry as **Testing**, every sign-in ends after 7 days.

## Search the web

Agents can search the web and read public pages, if whoever runs your server [turned it on](host.md#web-access). In a shell:

```sh
zack web search "axum release"
zack web read https://example.com
```

If your server also has [a browser for agents](host.md#a-browser-for-agents), an agent opens pages there, clicks and types. You can watch and stop it on `/agents`.

The question goes to public search engines, so keep customers' names and secrets out of it.

## Stop

Press **End** under **Access** to take a service away from somebody. **Disconnect** on the page of the service ends it for everybody and deletes the sign-in on your server. Remove Zack in the settings of the service as well.
