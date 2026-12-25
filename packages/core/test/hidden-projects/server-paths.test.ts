import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import {
  hidesFrom,
  knownPush,
  mayRead,
  nobody,
  quotableOn,
  readFor,
  type Subject,
  sameReaders,
} from "../../src/acl/recipients.ts";
import {
  type AgentModelReply,
  composeUserMessage,
  FakeAgentModel,
  openSession,
  runAgentTurn,
  startTurn,
} from "../../src/agent/index.ts";
import {
  createCrmContact,
  listCrmContacts,
  updateCrmContact,
} from "../../src/crm.ts";
import { resultRows } from "../../src/db/index.ts";
import { everyoneId } from "../../src/db/schema-ours.ts";
import {
  type Actor,
  callOp,
  FakeExtractor,
  getFile,
  type OpContext,
  OpError,
  type OpInput,
  type OpName,
  schema as s,
  storeFile,
} from "../../src/index.ts";
import { catalog } from "../../src/ops/sources.ts";
import { sendPush } from "../../src/push.ts";
import { sendRelayMessage } from "../../src/relay.ts";
import * as w from "./world.ts";

/**
 * What the server sends or reads on its own, outside an operation: nothing of
 * the hidden project may reach Tom, or agent B, who works only in the other.
 */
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
/** Each call in its own savepoint, so a refused one leaves the rest usable. */
const caller =
  (tx: Db, more: Partial<OpContext> = {}) =>
  <N extends OpName>(actor: Actor, name: N, input: OpInput<N>) =>
    tx.transaction((inner) =>
      callOp({ ...w.ctx(actor), db: inner, ...more }, name, input),
    );
const refusal = (promise: Promise<unknown>) =>
  promise.then(
    () => undefined,
    (error) => {
      if (error instanceof OpError) return error;
      throw error;
    },
  );
/** Rights change with the full role, also where the suite forces the rules. */
async function leaveFounders(tx: Db) {
  const mode = process.env.ZACK_ACL;
  delete process.env.ZACK_ACL;
  try {
    await caller(tx)(w.boss, "group.member", {
      group: "Founders",
      person: "fee",
      member: false,
    });
  } finally {
    if (mode !== undefined) process.env.ZACK_ACL = mode;
  }
}
const firstId = async (tx: Db, table: string, project: string) =>
  resultRows<{ id: string }>(
    await tx.execute(
      sql`select id from ${sql.identifier(table)} where project_id = ${project} limit 1`,
    ),
  )[0]?.id;

it("knows who may read a record of every kind", async () => {
  await takenBack(async (tx) => {
    for (const world of [w.management, w.regular]) {
      const secret = world === w.management;
      const records: [Subject, string | undefined][] = [
        ["project", world.project],
        ["task", await firstId(tx, "task", world.project)],
        ["doc", await firstId(tx, "doc", world.project)],
        ["idea", await firstId(tx, "idea", world.project)],
        ["meeting", await firstId(tx, "meeting", world.project)],
        ["time_entry", await firstId(tx, "time_entry", world.project)],
        ["channel", `project:${world.values.slug[0]}`],
        ["channel", `task:${world.values.number[0]}`],
      ];
      for (const [kind, id] of records) {
        expect(id, kind).toBeDefined();
        const may = (who: string) => mayRead(tx, who, kind, id as string);
        expect(await may(w.tom.id), kind).toBe(!secret);
        expect(await may(w.agentB.id), kind).toBe(!secret);
        expect(await may(w.agentA.id), kind).toBe(secret);
        expect(await may(w.founder.id), kind).toBe(true);
        expect(await may(w.boss.id), kind).toBe(true);
        // Both projects have a group, so neither is open to everyone.
        expect(await may(nobody), kind).toBe(false);
      }
    }
    expect(await hidesFrom(tx, w.tom.id)).toBe(true);
    expect(await hidesFrom(tx, w.founder.id)).toBe(false);
  });
});

it("sends a push only to someone who may read what it is about", async () => {
  await takenBack(async (tx) => {
    const send = vi.fn(async (..._args: unknown[]) => 201);
    const push = { publicKey: "k", origin: "https://zack.example.test", send };
    await tx.insert(s.pushSubscription).values(
      [w.tom, w.boss].map(({ id, handle }) => ({
        actorId: id,
        endpoint: `https://fcm.googleapis.com/fcm/send/${handle}`,
        p256dh: "key",
        auth: "auth",
        device: handle,
      })),
    );
    const reaches = async (who: Actor, tag: string) => {
      send.mockClear();
      await sendPush(tx, push as never, who.id, {
        title: `About ${tag}`,
        body: "Text",
        tag,
        path: "/",
      });
      return send.mock.calls.length === 1;
    };
    const tags = (world: w.World, meeting: string, request: string) => [
      `zack-task-${world.values.number[0]}`,
      `zack-idea-${world.values.number[1]}-comment`,
      `zack-relay-project:${world.values.slug[0]}`,
      `zack-relay-task:${world.values.number[0]}`,
      `zack-budget-${world.project}-hours-2026-06`,
      `zack-meeting-${meeting}`,
      `zack-request-${request}`,
    ];
    const requestOf = async (num: unknown) =>
      resultRows<{ id: string }>(
        await tx.execute(
          sql`select r.id from request r join task t on t.id = r.task_id where t.num = ${num} limit 1`,
        ),
      )[0].id;
    for (const world of [w.management, w.regular])
      for (const tag of tags(
        world,
        (await firstId(tx, "meeting", world.project)) as string,
        await requestOf(world.values.number[0]),
      )) {
        expect(await reaches(w.tom, tag), tag).toBe(world === w.regular);
        expect(await reaches(w.boss, tag), tag).toBe(true);
      }
    // A kind of push nobody listed yet stays away from limited people.
    expect(await reaches(w.tom, "zack-brand-new-1")).toBe(false);
    expect(await reaches(w.boss, "zack-brand-new-1")).toBe(true);
    expect(await reaches(w.tom, "zack-push-test")).toBe(true);
  });
});

it("knows the subject of every push in the source", () => {
  const id = crypto.randomUUID();
  const root = join(import.meta.dirname, "../../src");
  const found = readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts") && !file.startsWith("acl"))
    .flatMap((file) => [
      ...readFileSync(join(root, file), "utf8").matchAll(/["`](zack-[^"`]*)/g),
    ])
    .map(([, tag]) =>
      tag.replace(/\$\{([^}]*)\}/g, (_, value) =>
        /num$/i.test(value) ? "7" : /channel/.test(value) ? "room:team" : id,
      ),
    )
    .filter((tag) =>
      /^zack-(task|idea|request|relay|meeting|budget|time|page|off|agent|pairing|key|push)-/.test(
        tag,
      ),
    );
  expect(found.length).toBeGreaterThan(10);
  expect(found.filter((tag) => !knownPush(tag))).toEqual([]);
});

it("puts only the reader's own pages into a digest, also after a loss", async () => {
  await takenBack(async (tx) => {
    for (const [word, owner] of [
      [hidden, w.tom],
      ["kolibriwort", w.tom],
      [hidden, w.founder],
      ["kolibriwort", w.founder],
    ] as const)
      await tx.execute(
        sql`update doc set owner_id = ${owner.id}, draft = true, archived_at = null
          where slug = ${`${owner === w.tom ? "page" : "second"}-${word}`}`,
      );
    await caller(tx)(w.boss, "doc.upkeep", { force: true });
    const digest = async (who: Actor) =>
      JSON.stringify(
        await tx
          .select()
          .from(s.memoryDigest)
          .where(eq(s.memoryDigest.actorId, who.id)),
      );
    expect(await digest(w.tom)).toContain("page-kolibriwort");
    expect(await digest(w.tom)).not.toContain(hidden);
    expect(await digest(w.founder)).toContain(`second-${hidden}`);
    const inbox = async () =>
      JSON.stringify(
        await caller(tx)(w.founder, "inbox.list", { includeAllKinds: true }),
      );
    expect(await inbox()).toContain(`second-${hidden}`);
    await leaveFounders(tx);
    expect(await inbox()).not.toContain(hidden);
  });
});

it("gives a retry no answer from a project that was lost", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const input = {
      title: `Count the crates ${hidden}`,
      project: management,
      idempotencyKey: "retry-after-loss",
    };
    const first = await call(w.founder, "task.create", input);
    expect(await call(w.founder, "task.create", input)).toEqual(first);
    await leaveFounders(tx);
    const error = await refusal(call(w.founder, "task.create", input));
    expect(error?.code).toBe("conflict");
    expect(JSON.stringify([error?.message, error?.hint])).not.toContain(hidden);
    const kept = await tx
      .select()
      .from(s.task)
      .where(eq(s.task.title, input.title));
    expect(kept).toHaveLength(1);
  });
});

it("tells only readers of a chat that they were mentioned", async () => {
  await takenBack(async (tx) => {
    const ctx = { ...w.ctx(w.founder), db: tx };
    const about = async (target: { channel?: string; task?: number }) => {
      const { id } = await sendRelayMessage(ctx, {
        ...target,
        body: "@tom @boss @agent-a @agent-b have a look",
      });
      const people = await tx
        .select({ handle: s.actor.handle })
        .from(s.relayUnread)
        .innerJoin(s.actor, eq(s.actor.id, s.relayUnread.actorId))
        .where(eq(s.relayUnread.messageId, id));
      return people.map(({ handle }) => handle).sort();
    };
    const signals = async () =>
      resultRows<{ handle: string }>(
        await tx.execute(
          sql`select a.handle from agent_signal g join actor a on a.id = g.agent_id where g.kind = 'mention' and g.task_id is null and g.request_id is null`,
        ),
      ).map(({ handle }) => handle);
    await tx.execute(sql`delete from agent_signal`);
    expect(await about({ channel: `project:${management}` })).toEqual(["boss"]);
    expect(await signals()).not.toContain("agent-b");
    expect(await signals()).toContain("agent-a");
    expect(await about({ channel: `project:${regular}` })).toEqual([
      "boss",
      "tom",
    ]);
    // Its person lost the project: what was not delivered yet is gone.
    await leaveFounders(tx);
    expect(await signals()).toEqual([]);
  });
});

it("gives a model only what the person it works for may read", async () => {
  await takenBack(async (tx) => {
    const known = async (who: Actor) =>
      JSON.stringify(await catalog(tx, w.ctx(who).now, who.id, null));
    expect(await known(w.founder)).toContain(hidden);
    for (const who of [w.tom, w.agentB]) {
      expect(await known(who)).toContain("kolibriwort");
      expect(await known(who)).not.toContain(hidden);
    }
    const secret = (await firstId(tx, "doc", w.management.project)) as string;
    const open = (await firstId(tx, "doc", w.regular.project)) as string;
    expect(await sameReaders(tx, secret, open)).toBe(false);
    expect(await sameReaders(tx, open, open)).toBe(true);
    // The facts of a hidden task never end up on a page others read.
    const quoted = async (page: string) =>
      JSON.stringify(
        await tx
          .select({ title: s.task.title })
          .from(s.task)
          .where(quotableOn("task", s.task.id, page)),
      );
    expect(await quoted(open)).not.toContain(hidden);
    expect(await quoted(secret)).toContain(hidden);
  });
});

it("keeps what a model found in a closed source in its project", async () => {
  await takenBack(async (tx) => {
    const evidence = "Please check the offer for the harbor.";
    const extractor = new FakeExtractor({
      tasks: [
        {
          title: "Check the harbor offer",
          evidence,
          confidence: 1,
          project: regular,
        },
      ],
      timeline: [
        {
          title: "Harbor offer discussed",
          kind: "meeting",
          project: regular,
          evidence,
        },
      ],
      projectStatuses: [{ project: regular, text: "Harbor waits.", evidence }],
    });
    const jobs: Promise<void>[] = [];
    await callOp(
      {
        ...w.ctx(w.founder),
        db: tx,
        extractor,
        background: (job) => void jobs.push(job),
      },
      "source.ingest",
      {
        kind: "transcript",
        title: "Harbor call",
        text: evidence,
        project: management,
      },
    );
    await Promise.all(jobs);
    const [task] = await tx
      .select()
      .from(s.task)
      .where(eq(s.task.title, "Check the harbor offer"));
    expect(task.projectId).toBe(w.management.project);
    const [other] = await tx
      .select()
      .from(s.project)
      .where(eq(s.project.id, w.regular.project));
    expect(JSON.stringify(other)).not.toContain("Harbor waits.");
    expect(
      JSON.stringify(await caller(tx)(w.tom, "task.list", {})),
    ).not.toContain("harbor");
    // The model itself was asked with the founder's rights, not with more.
    expect(extractor.inputs).toHaveLength(1);
  });
});

it("answers a taken address of a hidden project like a free one", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const slugs = async (field: "project" | "doc") =>
      resultRows<{ slug: string }>(
        await tx.execute(
          sql`select slug from ${sql.identifier(field)} where slug like ${`%-${hidden}-%`} or slug like '%-freiwort%'`,
        ),
      )
        .map(({ slug }) => slug)
        .sort();
    const shape = (answer: unknown, word: string) =>
      Object.keys(answer as object)
        .sort()
        .concat(JSON.stringify(answer).includes("already") ? [word] : []);
    const who = w.tom;
    // Tom makes subprojects where he is Admin.
    await tx.execute(
      sql`update ours_group_project r set level = 'admin' from ours_group g where g.id = r.group_id and g.name = 'Team'`,
    );
    await tx.execute(sql`select set_config('zack.rights', '', true)`);
    const parent = "plan-kolibriwort";
    const taken = await call(who, "project.create", {
      slug: management,
      name: "Mine",
      parent,
    });
    const free = await call(who, "project.create", {
      slug: "plan-freiwort",
      name: "Mine too",
      parent,
    });
    expect(shape(taken, "x")).toEqual(shape(free, "x"));
    // Twice: the next number.
    await call(who, "project.create", {
      slug: management,
      name: "Again",
      parent,
    });
    await call(who, "doc.create", {
      slug: `page-${hidden}`,
      title: "My page",
    });
    expect(await slugs("project")).toEqual([
      "plan-freiwort",
      `${management}-2`,
      `${management}-3`,
    ]);
    expect(await slugs("doc")).toEqual([`page-${hidden}-2`]);
    // Renaming: one sentence, whoever holds the address.
    await tx.execute(
      sql`insert into project (slug, name, tier, parent_id) select 'plan-offenwort', 'Open', 'produkt', id from project where slug = ${parent}`,
    );
    const rename = (newSlug: string) =>
      refusal(
        call(w.tom, "project.update", { slug: "plan-freiwort", newSlug }),
      );
    const [secret, visible] = [
      await rename(management),
      await rename("plan-offenwort"),
    ];
    expect(secret?.message).toBe("Choose another address.");
    expect([secret?.code, secret?.message, secret?.hint]).toEqual([
      visible?.code,
      visible?.message,
      visible?.hint,
    ]);
    expect(await rename("plan-ganzfrei")).toBeUndefined();
    // From whom nothing is hidden reads the author's own refusal.
    const full = await refusal(
      call(w.boss, "project.create", { slug: management, name: "No" }),
    );
    expect(full?.message).not.toBe("Choose another address.");
  });
});

it("closes customers and uploads to those without the project", async () => {
  await takenBack(async (tx) => {
    const as = (actor: Actor) => ({ ...w.ctx(actor), db: tx });
    const add = (actor: Actor, project: string) =>
      createCrmContact(as(actor), {
        project,
        name: `Contact of ${project}`,
      } as never);
    const secret = (await add(w.founder, management)) as { id: string };
    await add(w.agentB, regular);
    for (const who of [w.tom, w.agentB]) {
      const no = await refusal(add(who, management));
      const missing = await refusal(add(who, "plan-nowhere"));
      expect([no?.code, no?.message]).toEqual([
        missing?.code,
        missing?.message?.replaceAll("plan-nowhere", management),
      ]);
      expect(
        (await refusal(updateCrmContact(as(who), secret.id, { name: "Mine" })))
          ?.code,
      ).toBe("not_found");
      const list = await readFor(tx, who.id, (db) =>
        listCrmContacts({ ...as(who), db }),
      );
      expect(JSON.stringify(list)).toContain(regular);
      expect(JSON.stringify(list)).not.toContain(hidden);
    }
    expect((await refusal(add(w.agentA, regular)))?.code).toBe("not_found");

    const upload = (actor: Actor) =>
      storeFile(as(actor), {
        name: "a.txt",
        mime: "text/plain",
        data: Buffer.from("a"),
      });
    expect(await refusal(upload(w.agentB))).toBeUndefined();
    await tx.execute(
      sql`update ours_agent_project set level = 'view' where agent_id = ${w.agentB.id}`,
    );
    expect((await refusal(upload(w.agentB)))?.code).toBe("forbidden");
  });
});

it("lets an agent attach its upload only where it may edit", async () => {
  await takenBack(async (tx) => {
    const ctx = (actor: Actor) => ({ ...w.ctx(actor), db: tx });
    const file = await storeFile(ctx(w.agentB), {
      name: "plan.txt",
      mime: "text/plain",
      data: Buffer.from("plan"),
    });
    const attach = (world: w.World) =>
      refusal(
        caller(tx)(w.agentB, "comment.add", {
          id: world.values.number[0] as number,
          text: `See /api/v1/files/${file.id}`,
        }),
      );
    const opens = async (who: Actor) =>
      !(await refusal(
        readFor(tx, who.id, (db) => getFile({ ...ctx(who), db }, file.id)),
      ));
    expect(await opens(w.tom)).toBe(false);
    expect((await attach(w.management))?.code).toBe("not_found");
    expect(await opens(w.agentA)).toBe(false);
    expect(await attach(w.regular)).toBeUndefined();
    expect(await opens(w.tom)).toBe(true);
    expect(await opens(w.agentA)).toBe(false);
    // Viewing is not enough.
    await tx.execute(
      sql`update ours_agent_project set level = 'view' where agent_id = ${w.agentB.id}`,
    );
    expect((await attach(w.regular))?.code).toMatch(/not_found|forbidden/);
  });
});

it("keeps a file that a hidden project still shows", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const store = () =>
      storeFile(
        { ...w.ctx(w.founder), db: tx },
        { name: "plan.txt", mime: "text/plain", data: Buffer.from("plan") },
      );
    const used = await store();
    const spare = await store();
    await call(w.founder, "comment.add", {
      id: w.management.values.number[0] as number,
      text: `See /api/v1/files/${used.id}`,
    });
    await leaveFounders(tx);
    const error = await refusal(
      call(w.founder, "file.delete", { id: used.id }),
    );
    expect(error?.code).toBe("conflict");
    expect(JSON.stringify([error?.message, error?.details])).not.toContain(
      hidden,
    );
    expect(
      await refusal(call(w.founder, "file.delete", { id: spare.id })),
    ).toBeUndefined();
  });
});

it("hides a suggestion whose input names a hidden record", async () => {
  await takenBack(async (tx) => {
    const ref = w.management.values.ref.find((x) =>
      String(x).startsWith("asset:"),
    );
    await tx.execute(
      sql`update portfolio_suggestion set input = jsonb_build_object('of', ${ref}::text)`,
    );
    const seen = (who: Actor) =>
      readFor(tx, who.id, (db) =>
        db.select({ id: s.portfolioSuggestion.id }).from(s.portfolioSuggestion),
      );
    expect(await seen(w.tom)).toEqual([]);
    expect((await seen(w.boss)).length).toBeGreaterThan(0);
  });
});

it("hides an old import batch that names a hidden page", async () => {
  await takenBack(async (tx) => {
    await tx.execute(sql`delete from memory_import`);
    for (const word of [hidden, "kolibriwort"])
      await tx.insert(s.memoryImport).values({
        actorId: w.boss.id,
        label: `Batch ${word}`,
        stats: {} as never,
        sidecar: [
          {
            doc: `page-${word}`,
            text: word,
            source: "s",
            confidence: 1,
            reason: "r",
          },
        ],
      });
    const labels = (who: Actor) =>
      readFor(tx, who.id, async (db) =>
        (await db.select().from(s.memoryImport)).map(({ label }) => label),
      );
    expect(await labels(w.tom)).toEqual(["Batch kolibriwort"]);
    expect(await labels(w.boss)).toHaveLength(2);
  });
});

it("does not look for detached rows while Everyone sees every project", async () => {
  await takenBack(async (tx) => {
    const attached = async () =>
      resultRows<{ found: unknown }>(
        await tx.execute(sql`select acl.attached() as found`),
      )[0].found;
    expect(await attached()).not.toBeNull();
    await tx.execute(
      sql`insert into ours_group_project select ${everyoneId}, id, 'view' from project`,
    );
    expect(await attached()).toBeNull();
    await tx.execute(sql`select set_config('zack.rights', '', true)`);
    // A deletion still works then.
    const task = await caller(tx)(w.boss, "task.create", { title: "Loose" });
    await caller(tx)(w.boss, "task.status", { id: task.num, status: "trash" });
    await caller(tx)(w.boss, "task.delete", { id: task.num });
  });
});

it("shows Zack in a shared thread nothing it read for someone else", async () => {
  const db = w.database.db;
  const project = (id: string): AgentModelReply => ({
    content: [
      {
        type: "tool_use",
        id,
        name: "zack_project",
        input: { action: "get", slug: management },
        caller: { type: "direct" },
      },
    ],
    stopReason: "tool_use",
  });
  const session = await openSession(db, "hidden:thread");
  const ask = async (requester: Actor, turnId: string) => {
    const model = new FakeAgentModel((_request, index) =>
      index === 0
        ? project(`tool-${turnId}`)
        : {
            content: [{ type: "text", text: "Done.", citations: null }],
            stopReason: "end_turn",
          },
    );
    const request = "How is it going?";
    const now = new Date();
    await startTurn(
      db,
      session.id,
      turnId,
      requester.id,
      composeUserMessage({ requester, now, request }),
    );
    await runAgentTurn({
      runtime: { db },
      model,
      sessionId: session.id,
      turnId,
      requester,
      via: "slack",
      request,
      authorizer: { authorize: async () => ({ writes: [] }) },
    });
    return JSON.stringify(model.requests.map(({ messages }) => messages));
  };
  expect(await ask(w.founder, "turn-1")).toContain(`Project ${hidden}`);
  // Tom's own look at the project comes back empty; the name he asked for stays.
  expect(await ask(w.tom, "turn-2")).not.toContain(`Project ${hidden}`);
  expect(await ask(w.founder, "turn-3")).toContain(`Project ${hidden}`);
});
