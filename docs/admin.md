# Projects, identities and history

<!-- operations: project timeline actor agent person token invite history me prime push area language -->
<!-- operations: group access line -->

Read `project.list` and `project.get` for project slugs, focus and status.
Use `project.create` with a slug, name and tier. Pass the new project slug
to `task.update` to move a task. Update projects with `project.update`,
`project.status`, and `project.archive`. Use `timeline.list`,
`timeline.add`, and `timeline.remove` for project milestones.

Use `prime` to load your current work and workspace context, or `me` to
confirm your identity. Use `actor.list` for human and agent handles.
A human creates an agent with `agent.create`. Use the handle returned by
`agent.create` for `token.create`, since the server may add an owner suffix
or a number. The raw token is shown once. A human
can inspect or revoke it with `token.list` or `token.revoke`. Use the token
at the read-only MCP endpoint to limit tools in a particular connection.
Tokens themselves inherit the actor’s permissions and remain valid until
revoked or the actor is disabled.
A person can make a limited token for their own chat bot with
`token.create`, `only: "inbox"` and `days` (90 by default, 365 at most). It
covers only that person's open inbox and its answers, and ends on its date. A human uses `agent.autonomy` to set the base action
policy for their own agents and `agent.action-policy` for a category on one agent.

The workspace owner invites a person by e-mail with `invite.create`
(address, optional name and mail language, `en` or `de`). From then on the
address may sign in, beside the server's `ZACK_ALLOWED_EMAILS`. The mail's
link signs the person in once within seven days; after that they sign in
with their address as usual. The mail goes out right after the invitation is
saved, outside the write lock; `invite.list` shows open invitations, each
with its `delivery` (`sent`, `sending` or `failed`), and the default mail
language. `invite.resend` mails a fresh link and ends the old
one, and `invite.withdraw` (preview with `dryRun`) withdraws an invitation
before it is used. `person.remove` ends access after that. Agents cannot
invite, so these operations are left out of grouped MCP (Code Mode and the
CLI list them).

Use `history.list` with a narrow filter such as task, project or `from`/`to`
dates. Pass the
event UUID to `history.revert` to undo an eligible change. Agents can only
revert eligible agent-authored changes. Later changes can make a revision
ineligible. On clients that manage notification devices, `push.list`,
`push.subscribe`, and `push.unsubscribe` manage Web Push subscriptions.

Preview `project.delete`, `person.remove` and `client.delete` with `dryRun`.
A human chooses whether to move or delete project content. The workspace
owner removes people and clients. Review reassignment, retained history and
irreversible revocations before applying. Use the [deletion guide](deletion.md)
for dependency choices.

Workspace owners can change areas with `area.set` and reverse the resulting
audit event through history. Read [Workspace areas](areas.md) or call `docs.get`
with `{"name":"areas"}`.

Choose English or German in Settings. `language.get` returns the person’s
choice, workspace default and resolved language. `language.set` accepts
`en`, `de` or `null` to follow the workspace. An owner can pass
`workspace: true` to set the workspace default, including `auto` to follow
each person’s browser or desktop system language.

- REST uses `POST /api/v1/op/language.set`.
- Grouped MCP uses `zack_people` with `action: "language.set"`. To inherit,
  pass `clear: ["language"]`. Read the current choice with `me`.
- Code Mode uses `zack.language.set({ language: "de" })`.
- CLI uses `zack language set de` or
  `zack language set --input '{"language":null}'`. Read with `zack language get`.

Agent-facing responses are in English. Use `prime.recipientLanguage` for the
agent’s person. `search`, `actor.list` and the person rows in `prime --names`
include `recipientLanguage` for other people.

A new project is hidden: only the workspace owner sees it until a group, or the
built-in group Everyone, gets a level in it. The levels are view, edit and
admin; `project.get` and `project.list` say the caller's own as `level`. Edit
changes the content; admin also changes the project itself, its custom fields
and its groups. The workspace owner, in person, manages groups in the browser or
with `group.list`, `group.create`, `group.rename`, `group.delete` and
`group.member`. `group.project` gives a group its level in a project, for the
owner and for an Admin of that project. In a subproject `none` closes it and
`parent` makes it follow its parent again; `access.explain` tells them who
sees a project and why, `access.sees` tells the owner what one person or agent
sees. Agents cannot call these. An agent sees what its
person sees, or only the projects its person chose for it: `me` then lists
them under `projects`, with view or edit. It writes only there, and never has
admin, except an agent of the workspace owner without projects of its own.
People choose with `access.projects` and `access.limit`, or in the browser under
Agents. A hidden project answers as if it did not exist. A write that
would show a hidden project, or a task or page from one, to everyone is refused
and names the projects; only the owner can repeat it with `openToEveryone`.
Moving a project so that other people see it than before is also for the owner.
