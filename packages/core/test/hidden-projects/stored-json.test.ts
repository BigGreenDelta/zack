import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { Audit } from "../../src/events.ts";
import {
  type ExtractionResult,
  type OpContext,
  schema as s,
} from "../../src/index.ts";
import { tellSwitchedOff } from "../../src/ops/switched-off.ts";
import {
  as,
  columns,
  hidden,
  management,
  meeting,
  num,
  proposals,
  regular,
  without,
} from "./stored.ts";
import * as w from "./world.ts";

/**
 * The rules follow foreign keys. An id, an address or a title inside a JSON
 * column has none, so each such column needs a decision here. Then every
 * writer that can put something of the hidden project on an open record does
 * so, and nobody it is hidden from may read it: stored-json-*.test.ts.
 */
beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

/**
 * names    a policy looks inside (`naming` in install.ts)
 * answer   what is out of sight is taken out of every answer (identity.ts)
 * own      a rule of its own, tested in rules.test.ts or server-paths.test.ts
 * row      tells only about its own row, which the foreign keys hide, or
 *          holds what someone typed there
 * server   no operation answers with it
 * none     settings, nothing of a project
 */
type Decision = "names" | "answer" | "own" | "row" | "server" | "none";
const decisions: Record<string, Decision> = {
  "actor.action_policy": "none",
  "actor.capability_profile": "none",
  "actor.run_default": "none",
  "actor.worker_delivery": "none",
  "actor.workspace_run_default": "none",
  // The buttons and the memory of a Slack thread.
  "agent_action.decline_input": "server",
  "agent_action.input": "server",
  "agent_action.meta": "server",
  "agent_session.journal": "server",
  "agent_session.messages": "server",
  "agent_session.meta": "server",
  "slack_job.payload": "server",
  "slack_job.state": "server",
  "agent_connection.hooks": "none",
  "agent_run.checkout": "row",
  "comment.patch": "row",
  "device_code.replacement": "none",
  "doc.playbook": "row",
  "doc_suggestion.base": "row",
  // Quotes only what readers of the page may read: quotableOn.
  "doc_suggestion.correction": "own",
  "doc_suggestion.playbook": "row",
  // acl_projects, from the keys of the rows and from what they name.
  "event.after": "own",
  "event.audience": "none",
  "event.before": "own",
  "event.changes": "own",
  "idea_comment.patch": "row",
  "idempotency_key.result": "own",
  // A card about a page goes with the page: `card` in install.ts.
  "inbox_item.meta": "names",
  "key_bundle.aliases": "none",
  "key_bundle.rules": "none",
  "key_lease.context": "answer",
  "key_lease.scope": "none",
  "meeting.documents": "row",
  // The tasks it touched are read with the reader's rights.
  "meeting.meta": "row",
  "meeting.participants": "row",
  "meeting.summary": "row",
  "meeting_connection.config": "none",
  "meeting_proposal.payload": "names",
  "memory_digest.lines": "own",
  "memory_import.sidecar": "own",
  "memory_import.stats": "none",
  "memory_upkeep_run.summary": "own",
  "oauth_access_token.confirmation": "none",
  "oauth_client.metadata": "none",
  "oauth_client_resource.metadata": "none",
  "oauth_refresh_token.confirmation": "none",
  "oauth_resource.custom_claims": "none",
  "oauth_resource.metadata": "none",
  // Server-only rows. The listener gets a checked prompt under a lease.
  "ours_chore.request": "own",
  "ours_chore.subject": "server",
  "ours_chore.answer": "server",
  // Only the group streams use these after checking both links.
  "ours_line_work.input": "server",
  "ours_line_work.answer": "server",
  "ours_line_work.used": "server",
  "ours_text_draft.help_until": "row",
  "playbook.steps": "row",
  "portfolio_suggestion.base": "names",
  "portfolio_suggestion.input": "names",
  "relay_message.metadata": "row",
  "request.action": "row",
  "request.approval": "row",
  "request.clarify": "row",
  "request.handoff": "answer",
  "request.prompt": "row",
  "request.question": "row",
  "source.meta": "answer",
  "task.clarifications": "row",
  // Dropped when the task moves to another project.
  "task.previous_run": "row",
  "task.run_preference": "none",
  "task.stand": "row",
  "time_week.template_rows": "answer",
  "worker.capabilities": "none",
  "workspace_setting.ai_notices": "none",
  "workspace_setting.ai_tier_models": "none",
};
it("has a decision for every JSON column", async () => {
  const found = (await columns()).map((at) => `${at.table}.${at.column}`);
  // Something new: does it name a task, project, page ... of its own accord?
  expect(found.filter((at) => !decisions[at])).toEqual([]);
  expect(Object.keys(decisions).filter((at) => !found.includes(at))).toEqual(
    [],
  );
});

type Db = OpContext["db"];

it("compares a meeting only with the tasks its owner may see", async () => {
  const spoken = `Z-${num(w.management)} is still open, who looks at it?`;
  const same = `We prepare the figures for the harbor.`;
  const result: Partial<ExtractionResult> = {
    tasks: [
      {
        title: "Look at the old one",
        duplicateOf: num(w.management),
        evidence: spoken,
        confidence: 0.9,
      },
      {
        title: `Prepare the figures ${hidden}`,
        evidence: same,
        confidence: 0.8,
      },
    ],
  };
  const text = `${spoken}\n${same}`;
  const tom = await meeting(w.tom, text, result);
  const own = await proposals(w.tom, tom);
  // Both are new tasks to Tom, and he can take them over.
  expect(own.map(({ kind }) => kind)).toEqual(["task", "task"]);
  expect(own.map(({ proposed }) => proposed.task)).toEqual([null, null]);
  const accepted = await as(w.tom, "meeting.accept", {
    id: tom,
    proposals: [own[0].id],
  });
  expect(accepted.accepted).toHaveLength(1);
});

it("shows a proposal only to those who may see what it names", async () => {
  const spoken = `Z-${num(w.management)} came up again, says the founder.`;
  const ring = "Somebody rings the notary on Monday.";
  const id = await meeting(w.founder, `${spoken}\n${ring}`, {
    tasks: [
      {
        title: "Take up the first one",
        duplicateOf: num(w.management),
        evidence: spoken,
        confidence: 0.9,
      },
      {
        title: "Ring the notary",
        project: management,
        evidence: ring,
        confidence: 0.8,
      },
    ],
  });
  expect(JSON.stringify(await proposals(w.founder, id))).toContain(
    `Prepare the figures ${hidden}`,
  );
  expect(await proposals(w.agentB, id)).toEqual([]);
  await without(async () => {
    expect(await proposals(w.founder, id)).toEqual([]);
  });
  // The address changes: the proposal still opens the right project.
  await as(w.boss, "project.update", {
    slug: management,
    newSlug: "plan-renamed",
  });
  const names = async () =>
    (await proposals(w.founder, id)).map(({ proposed }) => proposed.project);
  expect(await names()).toContain("plan-renamed");
  expect(await proposals(w.agentB, id)).toEqual([]);
  await as(w.boss, "project.update", {
    slug: "plan-renamed",
    newSlug: management,
  });
  expect(await names()).toContain(management);
  // Deleted by an owner who sees less by now: nothing of it stays.
  await without(async () => {
    await as(w.founder, "meeting.delete", { id });
  });
  expect(
    await w.query(`select id from meeting_proposal where meeting_id = '${id}'`),
  ).toEqual([]);
  expect(
    await w.query(
      `select id from event where changes::text like '%Somebody rings the notary%'`,
    ),
  ).toEqual([]);
});

it("says nothing about someone switched off when all of it is hidden", async () => {
  const [task] = await w.database.db
    .select()
    .from(s.task)
    .where(eq(s.task.num, num(w.management)));
  const undo = new Error("take back");
  await w.database.db
    .transaction(async (tx) => {
      await tx
        .update(s.task)
        .set({ assigneeId: null, status: "todo" })
        .where(eq(s.task.id, task.id));
      for (const person of [w.tom, w.founder]) {
        const after: ((db: Db) => Promise<void>)[] = [];
        const audit = new Audit(tx, {
          actorId: w.boss.id,
          via: "ui",
          op: "actor.disable",
          at: new Date().toISOString(),
        });
        const push = { publicKey: "k", origin: "https://zack.example.test" };
        await tellSwitchedOff(
          {
            ...w.ctx(w.boss),
            db: tx,
            audit,
            push: { ...push, send: async () => 201 },
            afterCommit: after,
          } as never,
          person,
          w.agentA,
          { tasks: [task] },
        );
        const cards = await tx
          .select()
          .from(s.inboxItem)
          .where(
            sql`${s.inboxItem.actorId} = ${person.id} and ${s.inboxItem.meta}->>'kind' = 'off'`,
          );
        expect([cards.length, after.length], person.handle).toEqual(
          person === w.tom ? [0, 0] : [1, 1],
        );
      }
      throw undo;
    })
    .catch((error) => {
      if (error !== undo) throw error;
    });
});

it("deletes a meeting of a closed project with the suggestion made from it", async () => {
  for (const skip of [false, true]) {
    const id = await meeting(w.tom, `The shed is sold, round ${skip}.`, {});
    await as(w.tom, "meeting.file", { id, project: regular });
    const [{ source }] = await w.query<{ source: string }>(
      `select source_id as source from meeting where id = '${id}'`,
    );
    const [{ suggestion }] = await w.query<{ suggestion: string }>(
      `insert into portfolio_suggestion (author_id, recipient_id, op, input, base, title, preview, source_id, evidence)
       values ('${w.agentB.id}', '${w.tom.id}', 'win.add', '{"sentence": "Shed sold"}', '{}', 'Shed sold', '', '${source}', 'The shed is sold') returning id as suggestion`,
    );
    await w.query(
      `insert into inbox_item (actor_id, kind, portfolio_suggestion_id) values ('${w.tom.id}', 'suggestion', '${suggestion}')`,
    );
    if (skip) {
      await w.query(`update meeting set state = 'asking' where id = '${id}'`);
      await as(w.tom, "meeting.discard", { id, skip });
    } else await as(w.tom, "meeting.delete", { id });
    expect(
      await w.query(
        `select id from portfolio_suggestion where id = '${suggestion}'`,
      ),
    ).toEqual([]);
  }
});
