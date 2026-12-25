import { and, eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { actAs } from "../../src/acl/identity.ts";
import { mayRead } from "../../src/acl/recipients.ts";
import { resultRows } from "../../src/db/index.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  OpError,
  type OpInput,
  type OpName,
  schema as s,
} from "../../src/index.ts";
import { sendPush } from "../../src/push.ts";
import * as w from "./world.ts";

/** This fork's own tables: custom fields, cards about a page, the Inbox setting. */
beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

type Db = OpContext["db"];
const hidden = "quarzmond";
const management = `plan-${hidden}`;
const regular = "plan-kolibriwort";
const undo = new Error("take back");
const takenBack = (run: (tx: Db) => Promise<void>) =>
  w.database.db
    .transaction(async (tx) => {
      await run(tx);
      throw undo;
    })
    .catch((error) => {
      if (error !== undo) throw error;
    });
let step = 0;
/** Each call in its own savepoint, so a refused one leaves the rest usable. */
const caller =
  (tx: Db) =>
  <N extends OpName>(actor: Actor, name: N, input: OpInput<N>) =>
    tx.transaction((inner) =>
      callOp(
        {
          ...w.ctx(actor),
          db: inner,
          now: new Date(Date.parse("2026-06-10T10:00:00Z") + step++ * 1000),
        },
        name,
        input,
      ),
    );
const refusal = (promise: Promise<unknown>) =>
  promise.then(
    () => undefined,
    (error) => {
      if (error instanceof OpError) return error;
      throw error;
    },
  );
/** The owner changes rights with the full role, whatever the suite forces. */
async function asOwner<T>(run: () => Promise<T>) {
  const mode = process.env.ZACK_ACL;
  delete process.env.ZACK_ACL;
  try {
    return await run();
  } finally {
    if (mode !== undefined) process.env.ZACK_ACL = mode;
  }
}
const leaveFounders = (tx: Db) =>
  asOwner(() =>
    caller(tx)(w.boss, "group.member", {
      group: "Founders",
      person: "fee",
      member: false,
    }),
  );
const move = (tx: Db, id: number, project: string) =>
  asOwner(() =>
    caller(tx)(w.boss, "task.update", {
      id,
      project,
      openToEveryone: true,
    } as never),
  );
const cards = (tx: Db, person: Actor) =>
  tx
    .select()
    .from(s.inboxItem)
    .where(
      and(
        eq(s.inboxItem.actorId, person.id),
        sql`${s.inboxItem.meta}->>'doc' like ${`%-${hidden}`}`,
      ),
    );
const seen = async (tx: Db, actor: Actor, table: string, word = hidden) =>
  actAs({ ...w.ctx(actor), db: tx }, async () =>
    resultRows<{ row: string }>(
      await tx.execute(
        sql.raw(`select t::text as row from public."${table}" t`),
      ),
    ).filter(({ row }) => row.includes(word)),
  );

it("takes cards about a page away with the page", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    // Applied at once on its own person's page: the third kind of card.
    const page = await call(w.agentA, "doc.get", { slug: `second-${hidden}` });
    await call(w.agentA, "doc.update", {
      slug: page.slug,
      agentNotes: `Note ${hidden}`,
      expectedUpdatedAt: page.updatedAt,
    });
    const mine = await cards(tx, w.founder);
    expect(mine.map(({ kind, meta }) => meta?.kind ?? kind).sort()).toEqual([
      "doc_change",
      "doc_report",
      "doc_suggestions",
    ]);
    const report = mine.find(({ meta }) => meta?.kind === "doc_report");
    // Before this version, that card knew its page by the address alone.
    await tx.execute(
      sql`update inbox_item set meta = meta - 'docId' where kind = 'doc_change'`,
    );
    // One that was dealt with stays in the list of cleared cards.
    await call(w.founder, "inbox.clear", { id: report?.id as string });
    const list = async () =>
      JSON.stringify([
        await call(w.founder, "inbox.list", { includeAllKinds: true }),
        await seen(tx, w.founder, "inbox_item"),
        await call(w.founder, "history.list", { limit: 100 }),
      ]);
    expect(await list()).toContain(hidden);
    const send = vi.fn(async (..._args: unknown[]) => 201);
    await tx.insert(s.pushSubscription).values({
      actorId: w.founder.id,
      endpoint: "https://fcm.googleapis.com/fcm/send/fee",
      p256dh: "key",
      auth: "auth",
      device: "Phone",
    });
    const push = () =>
      sendPush(
        tx,
        {
          publicKey: "k",
          origin: "https://zack.example.test",
          send,
        } as never,
        w.founder.id,
        {
          title: "Card",
          body: "Text",
          tag: `zack-page-${report?.id}`,
          path: "/inbox",
        },
      );
    await push();
    expect(send).toHaveBeenCalledTimes(1);
    await leaveFounders(tx);
    expect(await list()).not.toContain(hidden);
    for (const { id } of mine)
      expect(await mayRead(tx, w.founder.id, "inbox_item", id)).toBe(false);
    await push();
    expect(send).toHaveBeenCalledTimes(1);
    // The page itself is gone: nobody can tell any more whose it was.
    await tx.execute(
      sql`update inbox_item set meta = meta || jsonb_build_object('docId', gen_random_uuid()) where id = ${report?.id}`,
    );
    expect(await list()).not.toContain(hidden);
  });
});

it("notes the page of a card in history", async () => {
  await takenBack(async (tx) => {
    const [card] = await cards(tx, w.founder);
    const { docId, doc: slug } = card.meta as { docId: string; doc: string };
    const refs = async (after: object | null) => {
      const [event] = await tx
        .insert(s.event)
        .values({
          actorId: w.founder.id,
          via: "ui",
          at: new Date().toISOString(),
          op: "inbox.clear",
          entity: "inbox_item",
          entityId: card.id,
          changes: [
            { entity: "inbox_item", id: card.id, before: null, after },
          ] as never,
          summary: "Cleared a card",
        })
        .returning({ id: s.event.id });
      const [row] = resultRows<{ refs: string[]; projects: string[] }>(
        await tx.execute(
          sql`select acl_refs as refs, acl_projects as projects from event where id = ${event.id}`,
        ),
      );
      return row;
    };
    // An entry without the card itself: the trigger has to ask the card.
    expect((await refs(null)).refs).toContain(docId);
    // As they are written: by id, and older ones by the address alone.
    for (const meta of [{ docId, doc: slug }, { doc: slug }]) {
      const { refs: found, projects } = await refs({ id: card.id, meta });
      expect(found).toContain(docId);
      expect(projects).toEqual([w.management.project]);
    }
  });
});

it("finds the pages of many cards without comparing each with each", async () => {
  await takenBack(async (tx) => {
    await tx.execute(
      sql`insert into doc (slug, title, created_by, updated_by, owner_id) select 'bulk-' || i, 'Bulk', ${w.boss.id}::uuid, ${w.boss.id}::uuid, ${w.boss.id}::uuid from generate_series(1, 1500) i`,
    );
    await tx.execute(
      sql`insert into inbox_item (actor_id, kind, title, meta) select ${w.boss.id}::uuid, 'notice', 'Bulk', jsonb_build_object('docId', d.id, 'doc', d.slug) from doc d, generate_series(1, 2) where d.slug like 'bulk-%'`,
    );
    await tx.execute(sql`analyze doc`);
    await tx.execute(sql`analyze inbox_item`);
    const [{ body }] = resultRows<{ body: string }>(
      await tx.execute(
        sql`select prosrc as body from pg_proc where oid = 'acl.below_page'::regproc`,
      ),
    );
    const query = /return query ([^;]+);/.exec(body)?.[1];
    if (!query) throw new Error("No query in acl.below_page");
    await tx.execute(
      sql`select set_config('zack.hidden', ${`{${w.management.project}}`}, true), set_config('zack.outside', 'true', true)`,
    );
    const plan = resultRows<{ "QUERY PLAN": string }>(
      await tx.execute(
        sql.raw(`explain ${query.replaceAll("(below)", "(1)")}`),
      ),
    ).map((row) => row["QUERY PLAN"]);
    // A nested loop is fine with an index, not with a condition on each pair.
    expect(plan.join("\n")).toContain("Anti Join");
    expect(plan.filter((line) => line.includes("Join Filter"))).toEqual([]);
  });
});

it("tells the workspace owner when a page's owner may not read it", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    await tx.execute(
      sql`update doc set owner_id = ${w.tom.id} where slug = ${`page-${hidden}`}`,
    );
    const page = await call(w.agentA, "doc.get", { slug: `page-${hidden}` });
    const suggested = await call(w.agentA, "doc.update", {
      slug: `page-${hidden}`,
      title: `Other ${hidden}`,
      expectedUpdatedAt: page.updatedAt,
    });
    expect(suggested).toMatchObject({ suggested: true, recipient: "boss" });
    expect(
      await call(w.agentA, "doc.report", {
        doc: `page-${hidden}`,
        text: "Something else is wrong",
      }),
    ).toMatchObject({ recipient: "boss" });
    expect(await cards(tx, w.tom)).toEqual([]);
    expect(await cards(tx, w.boss)).toHaveLength(2);
  });
});

it("lets an agent that may only read suggest and report, not change", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    await call(w.founder, "access.limit", {
      agent: w.agentB.handle,
      projects: [{ project: regular, level: "view" }],
    });
    const slug = "page-kolibriwort";
    const before = await call(w.agentB, "doc.get", { slug });
    expect(
      await call(w.agentB, "doc.update", {
        slug,
        title: "A better name",
        expectedUpdatedAt: before.updatedAt,
      }),
    ).toMatchObject({ suggested: true, recipient: "fee" });
    expect(
      await call(w.agentB, "doc.report", { doc: slug, text: "Out of date" }),
    ).toMatchObject({ reported: true, recipient: "fee" });
    // What no page has goes to the workspace owner.
    expect(
      await call(w.agentB, "doc.report", { text: "No page about parcels" }),
    ).toMatchObject({ recipient: "boss" });
    expect((await call(w.agentB, "doc.get", { slug })).title).toBe(
      before.title,
    );
    const task = w.regular.values.number[0] as number;
    for (const attempt of [
      () =>
        call(w.agentB, "doc.remember", {
          doc: slug,
          text: "A fact",
          source: "Mail",
        }),
      () =>
        call(w.agentB, "task.update", {
          id: task,
          customFields: { "Field kolibriwort": "Blue kolibriwort" },
        }),
      () =>
        call(w.agentB, "doc.report", { doc: `page-${hidden}`, text: "Wrong" }),
    ])
      expect((await refusal(attempt()))?.code).toMatch(/forbidden|not_found/);
  });
});

it("lets an agent with its own projects fill fields, not change them", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const id = w.regular.values.number[0] as number;
    await call(w.agentB, "task.update", {
      id,
      customFields: { "Field kolibriwort": "Blue kolibriwort" },
    });
    expect((await call(w.agentB, "task.get", { id })).customFields).toEqual({
      "Field kolibriwort": "Blue kolibriwort",
    });
    const field = { project: regular, field: "Field kolibriwort" };
    for (const attempt of [
      () =>
        call(w.agentB, "field.add", {
          project: regular,
          name: "More",
          kind: "text",
        }),
      () => call(w.agentB, "field.update", { ...field, newName: "Other" }),
      () => call(w.agentB, "field.archive", field),
      () => call(w.agentB, "field.restore", field),
      () => call(w.agentB, "inbox.settings", { suggestions: "daily" }),
    ])
      expect((await refusal(attempt()))?.code).toBe("forbidden");
    // A preference of a person's own, also of one from whom projects are hidden.
    expect(
      await call(w.tom, "inbox.settings", { suggestions: "daily" }),
    ).toEqual({ suggestions: "daily" });
  });
});

it("keeps a value with the project of its field after the task has left it", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const id = w.management.values.number[0] as number;
    await tx.execute(
      sql`update task set title = 'Moved', body = null, tags = '{}' where num = ${id}`,
    );
    await move(tx, id, regular);
    const task = await call(w.tom, "task.get", { id });
    expect(JSON.stringify(task.customFields)).not.toContain(hidden);
    expect(await seen(tx, w.tom, "ours_task_field_value")).toEqual([]);
    expect(await seen(tx, w.founder, "ours_task_field_value")).toHaveLength(1);
    await call(w.tom, "task.status", { id, status: "trash" });
    // Tom would delete a value he does not see, and undo could not restore it.
    for (const dryRun of [true, false]) {
      const refused = await refusal(
        call(w.tom, "task.delete", { id, time: "delete", dryRun }),
      );
      expect(refused?.message).toContain("custom fields");
      expect(JSON.stringify([refused?.hint, refused?.details])).not.toContain(
        hidden,
      );
    }
    await call(w.tom, "task.restore", { id, reason: "Not yet." });
    // Back home it has its value again.
    await call(w.founder, "task.update", { id, project: management });
    expect((await call(w.founder, "task.get", { id })).customFields).toEqual({
      [`Field ${hidden}`]: `Red ${hidden}`,
    });
  });
});

/** Tom may change the fields of the open project, and nothing hidden. */
const makeAdmin = (tx: OpContext["db"]) =>
  tx
    .execute(
      sql`update ours_group_project r set level = 'admin', project_id = project_id from ours_group g where g.id = r.group_id and g.name = 'Team'`,
    )
    .then(() => tx.execute(sql`select set_config('zack.rights', '', true)`));

it("refuses a change of choices that a hidden task still uses, and its undo", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const field = { project: regular, field: "Field kolibriwort" };
    const [red, blue] = ["Red kolibriwort", "Blue kolibriwort"];
    // A free choice changes as before; the undo of that is the second half.
    await makeAdmin(tx);
    await call(w.tom, "field.update", {
      ...field,
      renameChoices: { [blue]: "Green" },
    });
    const id = w.regular.values.number[0] as number;
    await call(w.tom, "task.update", {
      id,
      customFields: { [field.field]: "Green" },
    });
    await call(w.founder, "task.update", { id, project: management });
    for (const change of [
      { renameChoices: { Green: "Yellow" } },
      { choices: [red], clearRemoved: true },
    ])
      expect(
        (await refusal(call(w.tom, "field.update", { ...field, ...change })))
          ?.message,
      ).toContain("where you cannot see them");
    const [event] = await tx
      .select({ id: s.event.id })
      .from(s.event)
      .where(eq(s.event.op, "field.update"));
    expect(
      (await refusal(call(w.tom, "history.revert", { id: event.id })))?.message,
    ).toContain("where you cannot see them");
    // Another choice is nobody's business but the project's.
    await call(w.tom, "field.update", {
      ...field,
      renameChoices: { [red]: "Crimson" },
    });
  });
});

it("undoes a new field only when no hidden task holds a value of it", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    await makeAdmin(tx);
    await call(w.tom, "field.add", {
      project: regular,
      name: "Size",
      kind: "text",
    });
    const [event] = await tx
      .select({ id: s.event.id })
      .from(s.event)
      .where(
        and(
          eq(s.event.op, "field.add"),
          sql`${s.event.changes}::text like '%"Size"%'`,
        ),
      );
    const id = w.regular.values.number[0] as number;
    await call(w.tom, "task.update", { id, customFields: { Size: "Large" } });
    await call(w.founder, "task.update", { id, project: management });
    expect(
      (await refusal(call(w.tom, "history.revert", { id: event.id })))?.message,
    ).toContain("where you cannot see them");
    await call(w.founder, "task.update", { id, project: regular });
    expect((await call(w.tom, "task.get", { id })).customFields).toMatchObject({
      Size: "Large",
    });
  });
});

it("ties the history of a value to the project of its field", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const id = w.management.values.number[0] as number;
    await move(tx, id, regular);
    // The value goes while the task is elsewhere.
    await call(w.founder, "field.update", {
      project: management,
      field: `Field ${hidden}`,
      choices: [`Blue ${hidden}`],
      clearRemoved: true,
    });
    expect(await seen(tx, w.founder, "event", `Red ${hidden}`)).not.toEqual([]);
    expect(await seen(tx, w.tom, "event", `Red ${hidden}`)).toEqual([]);
  });
});

it("lets an agent edit a page of its project that links to one outside", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const slug = "second-kolibriwort";
    const page = await call(w.agentB, "doc.get", { slug });
    await call(w.agentB, "doc.update", {
      slug,
      bodyMd: "Now only [[handbook]].",
      expectedUpdatedAt: page.updatedAt,
    });
    expect((await call(w.agentB, "doc.get", { slug })).bodyMd).toBe(
      "Now only [[handbook]].",
    );
  });
});
