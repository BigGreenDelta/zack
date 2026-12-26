# Inbox cards

Everything in the Inbox that needs a person's decision is a **card** in one stack: same
gestures, one counter, one empty state, one order. A card type is **one file**; the stack
knows nothing about kinds.

## Add a card type

Create `apps/web/src/inbox/cards/<name>.card.tsx` and export `cardType`. It is picked up by
`import.meta.glob` in `inbox/registry.ts`; nothing else to register.

```ts
export const cardType: CardType = {
  id: "connect",
  groupKey: (item) => (item.kind === "agent_connected" ? `connect:${item.id}` : null),
  useCards: (items, env) => items.filter(...).map((item): Card => ({ ... })),
};
```

- `groupKey` is pure. It says whether an inbox row is this type's (`null` = not mine) and
  returns the server's card key (`item.card`). A row no card type claims is still shown by
  the registry as a plain card.
- `useCards` is a hook (queries for what the row lacks). Return cards only when complete.
- Types, with docs: `inbox/contract.ts`. German text lives in one `text` object per file.

## The card contract

| Field | Meaning |
| --- | --- |
| `key`, `type`, `at`, `due?` | identity and order |
| `eyebrow`, `chip?`, `from?`, `title`, `why?`, `body?`, `ask?`, `meta?`, `project?` | the same regions on every card; the frame draws source (person, own agent, another's agent) and project from `from` and `project` |
| `question?` | a question with options: taller options, the glut glow |
| `group?` | only for a card without rows; the registry places every other card by its rows' `role` |
| `facts?` | exactly what is approved (name + value), shown in full, never cut |
| `options` (0 to 4) | `label`, `hint?`, `tone`, `swipe?`, `arm?`, `ask?`, `run`, `undo?`, `step?`, `details?` (opens the details instead of deciding) |
| `replies?` | free-text answers (key R); `secret` for credentials; `optional` lets it be sent empty (a reason a person may skip); `note` is said beside the field, in the card and in its details |
| `detail?` | opens in place on tap, click or Enter (Esc closes); the card keeps its size |
| `open?` | opens the thing itself (O) |
| `items` | the inbox rows the card stands for; hidden at once when decided |

## Blocker or record

A **blocker** stops a person or an agent until this person acts: a question with options, an
approval before a step that cannot be undone, a hand-over, something a colleague (or a
colleague's agent) puts on this person's plate. Blockers are the pile.

A **record** ("Notiert") is something an agent wrote down for its own work, or for another
agent of the same person. Nobody waits for it. It is not in the pile and not in the counter; it
sits in the **Notiert** list under the pile (grouped by agent, one action for all, one per row,
a sentence that says what it is).

Anything a person can only acknowledge, and that blocks nobody, is a record too: an
informational notice from the background AI, a time-budget warning or reminder, a harness
prompt that can only be answered in its terminal ("Gesehen" only), a question whose fallback was
applied (its agent went on; the row offers **Trotzdem antworten** through `answerLate`), a returned or withdrawn
hand-over or request, a change a person's own agent applied to one of their wiki pages or a
clean duplicate merge applied by nightly upkeep (`doc_change`: "Passt" or "Zurücknehmen",
which reverts the whole change or merge in one step; only the page's person or a workspace
owner may press it), the one-time "Bereiche prüfen" hint, and a daily digest whose lines are
only hints or notices (tasks that look alike, broken links, already-dormant projects, or a
statement the nightly source check found no backing for).

A new agent connection is a record. An `agent_connected` row whose `action` is one of
`waitingActions` is a blocker: an agent that lost its connection (`reconnect`) stands still until
its person pastes the prompt again, and so does the work of someone who was switched off
(`reassign`, below). A `notice` with `reconnect` says that Google Meet brings no meetings any more.
A `notice` with `review-suggestions` or `review-report` is a card about a wiki page
(`packages/core/src/page-cards.ts`): suggestions that wait on it, or a report that something is
missing or wrong. Such a card sets `unfolded`, so its `detail` is shown at once.

One shared answer, `packages/core/src/inbox-cards.ts` (`@zack/core/inbox-cards`), says for
every row which card it belongs to (`inboxCardKey`: an assigned and an answer row of one task
are one card) and whether that card waits (`inboxRowRole`; the draft decision itself stays in
`ops/records.ts`). `inbox.list` stamps `card` and the card's `role` on every row, and every
number a person sees is `waitingCards(rows).length`: the pile, your desk, the app
badge, the push badge, `prime` and Slack's digest. Card types do not carry a placement rule:
the registry puts a card in Notiert when all its rows are records. A mention and a draft
taken from a source wait for a person, so they are pile cards, also when the person's own agent
took it: what was promised in a call must not lie unseen under Notiert.

An `assigned` row for a task an **agent made for its own person** (or for another agent of
that person) is a record as well ("Gesehen", the task stays as it is). It is the same circle
rule as drafts (`inOwnCircle`), and the row does not say whether the agent created the task
confirmed or assigned it later: either way the agent put work on its own person's list.
Whatever a colleague or a colleague's agent assigns, and a task handed back with a comment,
still waits. `inboxRoleSql` (`ops/records.ts`) says the same in SQL for Slack's instant notice.

## Three lines

Every card says why you see it (`why`), what is needed (`ask`) and, on the affirmative option,
what it does (`hint`). A generic "Freigeben" stays only where it is an approval of a step.
A card that would have nothing to decide belongs in Notiert.

## Order

`inbox/order.ts`: first what an agent is stopped on until this person acts (`waiting`: an open
key request, approval, credential, take-over or question, not a terminal prompt or a hand-over
someone else decides) and a blocker that names them (`blockerNamesYou`), the earliest deadline first; then people before agents; then the earlier
deadline; then arrival; then key. The pile holds blockers only, so no kind is special: a card
says itself whether someone waits on it.

`reconcile` keeps the order a person is working in: new cards join the **end**, removed ones
drop out. Nothing jumps under the thumb. When a waiting card arrives behind a card nobody waits
on (`waitingBehind`), one quiet line above the pile says who waits and on what; a click or `F`
brings it to the front. A card the person put back (↓) is not named again. Stack and List show
the same queue and the same line; the desktop does the same (`Model::waiting_behind`).

A request opened from its link after it ended (`/inbox?r=<id>`) says what it settled on: the keys
released, then who answered, when and through which door (`request.list` `answeredBy`,
`answeredVia`: `ui`, `desktop`, `slack`, `api`, `cli`, `mcp` or `system`), or what happened when
nobody answered by the deadline. The door comes from the audit event of `request.answer`; a change
made in the signed-in desktop app carries `app: true` there, because its requests arrive as `api`.
Answers from before that mark read as `api`.

## Directions

Same meaning on every card type: **right** = yes / confirm / the recommended option,
**left** = no / not now (discard, back to backlog, give back). At most one option per
direction. A direction without an option moves the card to the back. Irreversible options
(`undo: "none"`) are marked `arm: true`: a swipe or arrow only arms them ("Nochmal"); the
number key or a tap does it; it disarms after 6 s.

## Keys

`1`–`4` option · `→` / `←` option in that direction · `↓` `J` next (card to the back) ·
`↑` `K` back · `Z` undo · `F` the waiting card named above the pile to the front · `R` focus the first free-text reply · `Enter` the recommended answer on a
question card, details on every other card (list view: opens the row) · `D` details on every card
(a tap on the card too) · `O` open the thing. A decision never blocks: the next key acts on the next card.

## Questions

A question with options (`question: true`) is taller, shows the consequence it can name (the
recommended one is marked), ends with a free-text row (**Etwas anderes …**, Something else, R, Enter sends) and,
after an answer, says for a moment where it went: `inbox/delivery.ts` (**Antwort ist bei X zugestellt** (Answer delivered to X), switching to **… arbeitet weiter**
(X resumed work) once the server sends `request.woke_at`).
Enter and `→` send the designated answer when there is one (a request's `recommended`). Task
questions have none (the API takes two or more plain options), so there Enter opens the details
and the person picks with `1`–`4`. A focused control keeps its own Enter.
For multiple choice, tick the options and confirm with `1`, `→` or Enter on the card. A recommended option starts checked. Assigned tasks offer **Annehmen** (Accept) and **Zurückgeben** (Hand back); a return asks for a reason and shows it on the sender’s card. A completed handoff return appears in Notiert. On a lost-run question, Enter takes over the work and opens delivery to the original requester.

A credential card says next to its field where the value goes: stored encrypted for the asking
agent, fetched once within an hour, then gone.
The free-text reply field accepts typed text.

## Noted proposals

Cards with `batch: { key, label }` in Notiert (Noted) show proposals from a person's own agent
without a source in one row, "44 Vorschläge von @agent" (44 proposals from @agent).
Its only action is "Durchsehen" (Review). Group approval is offered once the proposals are shown.

## Bursts

Proposals from one agent for one person in one go are **one card**,
"47 Vorschläge von @agent" (47 proposals from @agent). One conversation gets one card
with its title (`sourceTitle`). Nothing is stored. `groupBursts` (`inbox-cards.ts`) re-keys the rows
`listInbox` stamps, so the counters follow without knowing about it. Only proposals that wait
for the person (`role: "blocker"`, with a task) take part.

- **One go:** same person, and either the same `source` (however long it took and whoever filed
  it), or one agent's stream with no gap over `burstGapMinutes` (20) and no more than
  `burstSpanHours` (2) in all. A pause or a long stream starts a second card; hours apart are
  never glued.
- **One conversation** has no ceiling (`draftLimit` counts drafts without a source), sends one push
  and one Slack message, and its drafts stay until the card is answered. What was filed from it is
  not filed from it again, also when the person dropped it.
- **One draft** is an ordinary card. A second one from the same agent turns it into a burst.
- **New drafts while open:** they join the card (same key while the first draft stays); the
  stack keeps the first-seen key, so a partly taken burst does not jump.
- **Look through, take, discard:** the card shows the first three, **Durchsehen** (Review) opens the
  list in place with a checkbox per draft. **Alle übernehmen** (Accept all) calls `task.approve` for all drafts.
  **k übernehmen** (Accept k) approves the checked ones. **Rest verwerfen** (Discard the rest) calls `task.reject` for the others.
  Every choice is `actions.run` with a chain, so one `Z` reverts the whole step. No new
  operation.
- **Keys:** 1 to 4 pick an option, ←/→ decide, Enter opens the list, Space
  ticks a draft.

## Who gets the card when work stops

The person who can act, once. `giver` (`ops/fields.ts`) names who gave a task: whoever assigned it,
else who made it; an agent stands for its person, taking a task is not giving it, and the workspace
owner steps in when the giver is gone. `reviewers` is the person the task is with, else the giver.
Neither ever names someone who may not see the task.

| What stopped | Card | For |
| --- | --- | --- |
| A run ended without a result, or somebody set a blocker | `mention` on the `blocker` comment | the people it names; if none, the person whose task it is, else the giver; never the author |
| A backlog task is about to lapse | `expiry` | `reviewers`; what an agent noted for itself stays the agent's (`expiryDecider`) |
| Work is ready for review, any weight | `approval` | the giver; for big work nobody else gave, the workspace owner |
| Someone was switched off, or an agent deleted | `agent_connected`, `action: "reassign"` | see below |

A review and an expiry come `from` whoever holds the task.

An agent that is switched off gives its open tasks back to the board; whoever gave them gets one
card, "@codex was switched off", with the tasks nobody works on. Deleting an agent, alone or with
its person (`agent.delete`, `person.remove`), does the same with "@codex was deleted", unless the
tasks went to a named person. Whoever did it gets no card. A routine that cannot run because
its assignee or its scheduler is switched off joins that card (or opens one) for the
person who scheduled it, at the first missed run only. When a person is switched off, the workspace
owner gets the same card for their open tasks, and the reviews, expiries and blockers that waited
for them go to who decides now, as they do on removal. **Öffnen** (Open) leads to the task, the
board, their list or the routines. The sweep shortens the card as tasks find somebody and clears it
when nothing is left (`ops/switched-off.ts`).

## What nobody read, and Google Meet

A meeting no model could read goes to its owner's agent: it stands in the agent's manual and wakes
it, without a card. An owner without a working agent gets the meeting's one card, whose `action` names what helps
(`unreadMeetingActions`): `retry` for a failure that may pass, `connect-agent` for one that will
not. Another try or an agent's answer clears it; proposals still open keep the card for themselves.
`inbox.list` lists it as a `notice` whose title says what is asked, because an app from before
(desktop 0.7.0 and older) would call the meeting settled; the web and the desktop know it by its
`action` and `meetingId`, and take the meeting's name from `meta.meetingTitle`.

Google Meet that stops is one `notice` with `action: "reconnect"` per outage, for the workspace
owner who connected it: after two refusals in a row (key, admin, permission), or after a day of
failures that usually pass. Its step leads to the Meetings page. The first sync that works, a new
connection or a disconnect clears it; put away, it does not come back in the same outage.

## Assignments and blockers

Tasks one sender put on this person's list are **one card**, "5 Aufgaben von Toni", also from
`groupBursts` (key `assigned:<sender>`), however far apart they came: they are open and on Today
already, and accepting only clears the card. **Alle annehmen** (Accept all) does for each what its
own card does. Ticked in the details, some are accepted or handed back; each opens from its row. A
single assignment, a task handed back with a reason, a task with a question and one that also
expires or needs review stay their own card. A snoozed row never joins an awake one. The sender is
whoever assigned the task, not who made it.

`inbox.list` bundles assignments only with `bundles: true`, as the web and the desktop ask. An app
from before (desktop 0.6.1) gets one card per task: it would show a key it does not know as the
first task and clear all of them on "Accept". Give any later card of several rows the same switch.

A card for a blocker (`commentKind: "blocker"`, while the task is still blocked) waits:
**Gelöst** (Resolved) runs `task.unblock` with the card's `comment`, refused when another blocker
has replaced it, and clears everyone's card for it. A new blocker clears all cards
of the old one.
Opening the task keeps the card.

## Undo and optimism

`run` goes through `useTaskActions().run({ undoLabel, ... })`: the history event is what
`Z` reverts. The stack hides the card before the call returns and brings it back if `run`
throws; a `conflict` (already decided elsewhere) keeps it gone and refetches. `undo: "none"` for what the server cannot revert (handoff decisions, credentials).

## Examples in the card registry

- `areas.card.tsx` shows the one-time **Bereiche prüfen** (Review areas) record in **Notiert** (Noted).
- `notice.card.tsx` shows background AI notices in **Notiert**.
- `time.card.tsx` puts submitted weeks in the stack for approval. Returned weeks, runaway timers, start reminders and budget warnings appear in **Notiert**.
