import { afterAll, beforeAll, expect, it } from "vitest";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

/** Reads with nothing of a project in them. */
const unrelated = [
  "area.list",
  "me",
  "actor.mentions_preview", // Only totals per actor, even for an owner.
  "token.list",
  "invite.list",
  "connection.request",
  "push.list",
  "language.get",
  "line.show",
  "worker.list",
  "worker.defaults",
  "worker.delivery-settings",
  "client.list",
  "time.settings",
  "time.preferences",
  "time.holidays",
  "time.absence_list",
  "time.balance",
  "time.parse",
  "docs.list",
  "docs.get",
  "playbook.list",
  "playbook.get",
  "key.groups",
  "key.list",
  "key.get",
  "key.versions",
  "key.status",
  "key.overview",
  "key.ssh-confirmed",
  "meeting.status",
];
/** Reads that can carry a project, but this fixture gives them nothing to say:
 * only the closed tables (rules.test.ts) speak for these. */
const unproven = [
  "ai.chores",
  "task.next",
  "run.preview",
  "worker.queue",
  "time.status",
  "time.active",
  "time.invoices",
  "time.invoice_draft",
  "time.suggest_day",
  "idea.round.status",
  "doc.import_list",
  "key.leases",
];
const known = new Set([...unrelated, ...unproven]);
// With the limited role forced on everyone, not even the owner reads the rights.
if (process.env.ZACK_ACL === "always")
  for (const name of ["group.list", "access.sees"]) known.add(name);

it("fills every table that follows a project", () => {
  expect([...new Set(w.problems)]).toEqual([]);
});

// Without this the other files could pass because nothing was asked for.
it("shows the hidden project to those who may see it, in the same reads", async () => {
  const silent: string[] = [];
  const crashed: string[] = [];
  for (const op of w.reads) {
    let found = false;
    let last = "";
    for (const actor of [w.boss, w.agentA, w.founder]) {
      for (const input of w.inputs(op, w.management)) {
        const text = await w.answer(actor, op.name, input);
        if (text.startsWith("CRASH") && !text.includes("grant service"))
          crashed.push(`${op.name} ${JSON.stringify(input)} ${text}`);
        last = `${actor.handle} ${JSON.stringify(input)} ${text.slice(0, 200)}`;
        found = !!w.trace(text, input, w.management);
        if (found) break;
      }
      if (found) break;
    }
    if (!found && !known.has(op.name)) silent.push(`${op.name}: ${last}`);
  }
  expect(crashed).toEqual([]);
  expect(silent).toEqual([]);
}, 300_000);
