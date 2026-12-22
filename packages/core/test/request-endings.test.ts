import { eq } from "drizzle-orm";
import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  groupBursts,
  isAssignmentsCard,
  requestAsks,
  waitingCards,
  waitingCount,
} from "../src/inbox-cards.ts";
import { renderRequestCopy } from "../src/inbox-copy.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  type OpOutput,
  provisionActor,
  schema,
} from "../src/index.ts";
import { manualBytes, manualItems, renderManual } from "../src/manual.ts";
import { filedElsewhere } from "../src/ops/requests.ts";
import { formatResult } from "../src/output.ts";

/**
 * How what one side asks of the other ends: a step only a person can do, a
 * question whose fallback was used, a blocker that names a colleague, work
 * handed over. Each failed quietly before.
 */

const start = new Date("2026-12-08T10:00:00Z");
const hours = (n: number) => new Date(+start + n * 3_600_000);
let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let toni: Actor;
let outsider: Actor;
let agent: Actor;
/** Each test in its own time and with no request of the one before. */
let base = 0;
beforeEach(async () => {
  base += 24 * 7;
  await database.db.delete(schema.inboxItem);
  await database.db.delete(schema.request);
});

const ctx = (actor: Actor, at = 0): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now: hours(base + at),
  origin: "https://zack.example.test",
});
const list = (actor: Actor, at = 0) =>
  callOp(ctx(actor, at), "inbox.list", {
    includeAllKinds: true,
    bundles: true,
  });
/** `prime` as an agent gets it, with its manual. */
const prime = (at: number, as = agent) =>
  callOp(ctx(as, at), "prime", {}) as Promise<
    OpOutput<"prime"> & { manual?: string }
  >;
const sweep = (at: number) => callOp(ctx(owner, at), "sweep", {});
const takeover = (at = 0, instruction = "Melde dich im Portal an") =>
  callOp(ctx(agent, at), "request.takeover", {
    instruction,
    where: "https://portal.example.test",
    deadline: hours(base + at + 1).toISOString(),
  });
const ask = (at = 0, text = "CSV oder XLSX?", to?: string, open = 1) =>
  callOp(ctx(agent, at), "request.ask", {
    activity: "Ich baue den Export.",
    blocker: "Zwei Formate sind möglich.",
    question: text,
    options: ["CSV", "XLSX"],
    recommended: "CSV",
    reason: "Das liest jedes Programm.",
    fallback: "Ich nehme CSV.",
    deadline: hours(base + at + open).toISOString(),
    to,
  });
const read = (id: string, at: number, as = agent) =>
  callOp(ctx(as, at), "request.list", { id }).then(
    ({ requests }) => requests[0],
  );

beforeAll(async () => {
  database = await createTestDb();
  const users = await database.db
    .insert(schema.user)
    .values(
      ["Nela Flock", "Toni Hartwig", "Mara Lind"].map((name, i) => ({
        id: `ending-${i}`,
        name,
        email: `ending-${i}@example.test`,
      })),
    )
    .returning();
  [owner, toni, outsider] = [
    await provisionActor(database.db, users[0]),
    await provisionActor(database.db, users[1]),
    await provisionActor(database.db, users[2]),
  ];
  await callOp(ctx(owner), "agent.create", { handle: "exporter" });
  [agent] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "exporter"));
}, 30_000);
afterAll(async () => database?.close());

describe("a step only the person can do", () => {
  it("stays one open card past its deadline, and the agent is told to wait, not that it failed", async () => {
    const step = await takeover();
    await sweep(30);
    const waited = await callOp(ctx(agent, 30), "request.wait", {
      id: step.id,
      seconds: 0,
    });
    expect(waited).toMatchObject({
      state: "pending",
      status: "input_required",
      fallbackAt: null,
    });
    expect((waited as { next?: string }).next).toMatch(
      new RegExp(`Still waiting: request ${step.id}.*Do not ask again`),
    );
    // One waiting card, for the person and in every count.
    const rows = await list(owner, 30);
    expect(
      rows.filter((row) => row.requestId === step.id).map((row) => row.role),
    ).toEqual(["blocker"]);
    const brief = await prime(30);
    expect(brief.requests ?? []).toEqual([]);
    expect(brief.openRequests).toMatchObject([
      { id: step.id, question: "Melde dich im Portal an", url: step.url },
    ]);
    expect(brief.manual).toContain(
      `Still waiting for a person, do not ask again: "Melde dich im Portal an" ${step.id}.`,
    );
    // Done days later, it reaches the agent as its answer.
    await callOp(ctx(owner, 40), "request.answer", {
      id: step.id,
      reply: "Erledigt",
    });
    expect(await read(step.id, 41)).toMatchObject({
      state: "answered",
      status: "completed",
      answer: "Erledigt",
    });
    await callOp(ctx(agent, 41), "request.ack", {
      id: step.id,
      outcome: "answered",
    });
  });

  it("can be declined or withdrawn after its deadline, and ends when its agent is gone", async () => {
    const declined = await takeover();
    const withdrawn = await takeover(0, "Lade die Rechnung herunter");
    await callOp(ctx(owner, 5), "request.answer", {
      id: declined.id,
      verdict: "no",
      reply: "Dazu fehlt mir der Zugang.",
    });
    const outgoing = await callOp(ctx(owner, 5), "request.list", {
      outgoing: true,
    });
    expect(outgoing.requests.map(({ id }) => id)).toEqual([withdrawn.id]);
    await callOp(ctx(agent, 5), "request.stop", {
      id: withdrawn.id,
      reason: "Hat sich erledigt.",
    });
    expect(await read(declined.id, 6)).toMatchObject({ verdict: "no" });
    expect(await read(withdrawn.id, 6)).toMatchObject({ state: "withdrawn" });
    expect(waitingCount(await list(owner, 6))).toBe(0);
    await callOp(ctx(agent, 6), "request.ack", {
      id: declined.id,
      outcome: "answered",
    });

    await callOp(ctx(owner, 6), "agent.create", { handle: "shortlived" });
    const [gone] = await database.db
      .select()
      .from(schema.actor)
      .where(eq(schema.actor.handle, "shortlived"));
    const orphan = await callOp(ctx(gone, 6), "request.takeover", {
      instruction: "Bestätige die Domain",
      where: "Domainanbieter",
      deadline: hours(base + 7).toISOString(),
    });
    await callOp(ctx(owner, 6), "actor.update", {
      handle: "shortlived",
      disabled: true,
    });
    await sweep(8);
    expect(await read(orphan.id, 8, owner)).toMatchObject({
      state: "fallback",
      asksYou: false,
    });
    await expect(
      callOp(ctx(owner, 8), "request.answer", {
        id: orphan.id,
        reply: "Erledigt",
      }),
    ).rejects.toMatchObject({ code: "conflict" });
    expect(
      (await callOp(ctx(owner, 8), "request.list", { open: true })).requests,
    ).not.toContainEqual(expect.objectContaining({ id: orphan.id }));
  });

  it("is one card however often the agent asks for the same step", async () => {
    const first = await takeover();
    // Again, also days after its deadline and with a new one.
    const again = await takeover(30);
    expect(again.id).toBe(first.id);
    expect(again).not.toHaveProperty("stillOpen");
    // Another place, another step or a task is another request.
    const task = await callOp(ctx(owner), "task.create", { title: "Portal" });
    const step = {
      instruction: "Melde dich im Portal an",
      where: "https://portal.example.test",
      deadline: hours(base + 31).toISOString(),
    };
    const ids = [
      first.id,
      (await takeover(30, "Bestätige die Domain")).id,
      ...(await Promise.all(
        [{ where: "https://admin.example.test" }, { task: task.num }].map(
          async (extra) =>
            (
              await callOp(ctx(agent, 30), "request.takeover", {
                ...step,
                ...extra,
              })
            ).id,
        ),
      )),
    ];
    expect(new Set(ids).size).toBe(4);
    // Once it is done, the same step can be needed again.
    await callOp(ctx(owner, 31), "request.answer", {
      id: first.id,
      reply: "Erledigt",
    });
    expect((await takeover(31)).id).not.toBe(first.id);
  });

  it("lists the agent's own open asks when it opens another one, and nobody else's", async () => {
    const first = await takeover();
    expect(first).not.toHaveProperty("stillOpen");
    const second = await ask();
    const third = await takeover(2, "Bestätige die Domain");
    // The question's deadline has passed; the step is still open.
    expect(third.stillOpen).toEqual([
      {
        id: first.id,
        question: "Melde dich im Portal an",
        url: first.url,
        since: expect.any(String),
      },
    ]);
    expect(second.stillOpen).toMatchObject([{ id: first.id }]);
    expect(third.next).toContain(`zack request stop ${third.id}`);
    await callOp(ctx(owner, 2), "agent.create", { handle: "neighbour" });
    const [neighbour] = await database.db
      .select()
      .from(schema.actor)
      .where(eq(schema.actor.handle, "neighbour"));
    const other = await callOp(ctx(neighbour, 2), "request.takeover", {
      instruction: "Melde dich im Portal an",
      where: "https://portal.example.test",
      deadline: hours(base + 3).toISOString(),
    });
    expect(other).not.toHaveProperty("stillOpen");
  });
});

describe("a question whose fallback was used", () => {
  it("leaves the pile for Noted and still takes a late answer that reaches the agent", async () => {
    const asked = await ask();
    expect(waitingCount(await list(owner))).toBe(1);
    // The agent waits, the deadline passes, it goes on with its fallback.
    expect(
      await callOp(ctx(agent, 2), "request.wait", { id: asked.id, seconds: 0 }),
    ).toMatchObject({ state: "fallback", fallbackAt: expect.any(String) });
    await callOp(ctx(agent, 2), "request.ack", {
      id: asked.id,
      outcome: "fallback",
    });
    const rows = await list(owner, 2);
    expect(waitingCount(rows)).toBe(0);
    expect(rows.find((row) => row.requestId === asked.id)?.role).toBe("record");
    const seen = await read(asked.id, 2, owner);
    expect(requestAsks(seen, owner.id, hours(base + 2))).toBe("late");
    expect(requestAsks(seen, outsider.id, hours(base + 2))).toBe("no");
    expect(
      (await callOp(ctx(owner, 2), "request.list", { open: true })).requests,
    ).toContainEqual(expect.objectContaining({ id: asked.id }));
    // Days later the person answers after all; the agent hears it.
    await callOp(ctx(owner, 50), "request.answer", {
      id: asked.id,
      reply: "XLSX",
    });
    const { requests, manual } = await prime(51);
    expect(requests).toMatchObject([{ id: asked.id, answer: "XLSX" }]);
    expect(manual).toContain(
      `- "CSV oder XLSX?" → XLSX · \`zack request ack ${asked.id} answered\``,
    );
    await callOp(ctx(agent, 51), "request.ack", {
      id: asked.id,
      outcome: "answered",
    });
    expect((await prime(52)).requests).toBe(undefined);
  });
});

describe("a session waiting in its terminal", () => {
  it("says which folder and machine waits since when, in the reader's words", async () => {
    const prompt = await callOp(ctx(agent, 0.05), "request.prompt", {
      harness: "claude",
      machine: "werkstatt",
      cwd: "/home/nela/worktrees/exporter/t3-1063",
      session: "s-1",
      key: "a".repeat(64),
      label: "Freigabe im Terminal erforderlich (Bash)",
      since: hours(base).toISOString(),
    });
    const [row] = (await list(owner, 0.05)).filter(
      (item) => item.requestId === prompt.id,
    );
    const where = "exporter/t3-1063";
    const time = hours(base).toLocaleTimeString("en-GB", {
      hour: "2-digit",
      minute: "2-digit",
      timeZone: "Europe/Berlin",
    });
    expect(row.title).toContain(where);
    const shown = await read(prompt.id, 0.05, owner);
    // An installed app shows the text as it is sent: the person's language.
    expect(shown.question.question).toBe(row.title);
    expect(renderRequestCopy(shown, "de").question.question).toBe(
      `${where} auf werkstatt wartet seit ${time}: Freigabe im Terminal erforderlich (Bash)`,
    );
    // Rendering again changes nothing: the words come from the stored facts.
    const twice = renderRequestCopy(renderRequestCopy(shown, "de"), "en");
    expect(twice.question.question).toBe(
      `${where} on werkstatt has been waiting since ${time}: Freigabe im Terminal erforderlich (Bash)`,
    );
  });
});

describe("a blocker that names a colleague", () => {
  it("goes first in their pile, and resolving it clears the card and tells who raised it", async () => {
    const task = await callOp(ctx(owner), "task.create", {
      title: "Zahlung freigeben",
      assignee: owner.handle,
    });
    // Twenty other things already lie there.
    for (let i = 0; i < 3; i++)
      await callOp(ctx(owner), "comment.add", {
        id: task.num,
        text: `@${toni.handle} zur Info ${i}`,
      });
    await callOp(ctx(owner, 1), "task.block", {
      id: task.num,
      text: `@${toni.handle} muss die Überweisung bei der Bank freigeben`,
    });
    const pile = waitingCards(await list(toni, 1), hours(base + 1));
    expect(pile).toHaveLength(4);
    expect(pile[0].rows[0]).toMatchObject({
      kind: "mention",
      commentKind: "blocker",
      task: task.num,
    });
    // A newer blocker that names them again takes the old card's place.
    await callOp(ctx(owner, 2), "task.block", {
      id: task.num,
      text: `@${toni.handle} muss die Überweisung bis heute Abend freigeben`,
    });
    expect(
      (await list(toni, 2)).filter((row) => row.commentKind === "blocker"),
    ).toHaveLength(1);

    await callOp(ctx(toni, 3), "task.unblock", { id: task.num });
    const left = await list(toni, 3);
    expect(left.some((row) => row.commentKind === "blocker")).toBe(false);
    // The plain mentions are still theirs to read.
    expect(left).toHaveLength(3);
    const { pulse } = await callOp(ctx(owner, 4), "prime", {});
    expect(pulse.unblocked).toMatchObject([
      { num: task.num, byHandle: toni.handle },
    ]);
    // Neither the one who resolved it nor a bystander gets that line.
    for (const reader of [toni, outsider])
      expect(
        (await callOp(ctx(reader, 4), "prime", {})).pulse.unblocked,
      ).toEqual([]);
    for (const row of left)
      await callOp(ctx(toni, 5), "inbox.clear", { id: row.id });
  });
});

describe("a blocker that was replaced", () => {
  it("leaves no card that could resolve the new one", async () => {
    const task = await callOp(ctx(owner), "task.create", {
      title: "Zugang einrichten",
      assignee: owner.handle,
    });
    const block = (at: number, text: string) =>
      callOp(ctx(owner, at), "task.block", { id: task.num, text });
    const card = async (who: Actor, at: number) =>
      (await list(who, at)).find((row) => row.commentKind === "blocker");
    await block(1, `@${toni.handle} muss den Zugang anlegen`);
    const old = await card(toni, 1);
    await block(2, `@${outsider.handle} muss die Rechnung zahlen`);
    // Toni is no longer the one it waits for.
    expect(await list(toni, 2)).toEqual([]);
    // A card still on Toni's screen resolves only what it shows.
    await expect(
      callOp(ctx(toni, 3), "task.unblock", {
        id: task.num,
        comment: old?.commentId ?? undefined,
      }),
    ).rejects.toMatchObject({ code: "conflict" });
    const now = await card(outsider, 3);
    expect(now?.blocker).toContain("Rechnung");
    // Said again in the same words, it is a new blocker.
    await block(4, `@${outsider.handle} muss die Rechnung zahlen`);
    await expect(
      callOp(ctx(outsider, 5), "task.unblock", {
        id: task.num,
        comment: now?.commentId ?? undefined,
      }),
    ).rejects.toMatchObject({ code: "conflict" });
    const latest = await card(outsider, 5);
    await callOp(ctx(outsider, 5), "task.unblock", {
      id: task.num,
      comment: latest?.commentId ?? undefined,
    });
    expect(
      (await callOp(ctx(owner, 6), "task.get", { id: task.num })).blocker,
    ).toBeNull();
  });
});

it("takes a deadline at any hour of the seventh day", async () => {
  const { id } = await ask(0, "Bis nächste Woche?", undefined, 7 * 24 + 5);
  expect(new Date((await read(id, 1)).deadline)).toEqual(
    hours(base + 7 * 24 + 5),
  );
  await expect(ask(0, "Viel später?", undefined, 8 * 24)).rejects.toMatchObject(
    { code: "validation" },
  );
});

describe("work handed over", () => {
  it("gives an app that does not ask for bundles one card per task, on every page", async () => {
    for (const title of ["Eins", "Zwei", "Drei"])
      await callOp(ctx(owner), "task.create", {
        title,
        assignee: toni.handle,
      });
    // What desktop 0.6.1 sends, with its own sign-in: it shows an unknown
    // key as its first task and clears every row of it on "Accept".
    const old = (input: { limit?: number; cursor?: string } = {}) =>
      callOp({ ...ctx(toni, 1), app: true }, "inbox.list", {
        includeAllKinds: true,
        ...input,
      });
    const rows = await old();
    expect(new Set(rows.map((row) => row.card)).size).toBe(3);
    expect(rows.every((row) => row.card === `task:${row.taskId}`)).toBe(true);
    const first = await old({ limit: 1 });
    expect(waitingCount(first, hours(base + 1))).toBe(3);
    const next = await old({ limit: 1, cursor: first[0].card });
    expect(next[0].taskId).not.toBe(first[0].taskId);
    // The web and the current desktop ask for it.
    expect(new Set((await list(toni, 1)).map((row) => row.card))).toEqual(
      new Set([`assigned:${owner.handle}`]),
    );
  });

  it("waits when a colleague hands over what the person's own agent made", async () => {
    const make = (title: string, assignee: string) =>
      callOp(ctx(agent), "task.create", { title, assignee, confirmed: true });
    await make("Vom Agent", owner.handle);
    const { num } = await make("Von Mara", agent.handle);
    await callOp(ctx(outsider), "task.assign", {
      id: num,
      assignee: owner.handle,
    });
    const roles = (await list(owner)).map((row) => [row.title, row.role]);
    expect(Object.fromEntries(roles)).toMatchObject({
      "Vom Agent": "record",
      "Von Mara": "blocker",
    });
  });

  it("names who assigned a task, not who made it", async () => {
    const give = async (title: string, by: Actor) => {
      const task = await callOp(ctx(owner), "task.create", { title });
      await callOp(ctx(by), "task.assign", {
        id: task.num,
        assignee: toni.handle,
      });
      return task;
    };
    const [first] = [
      await give("Von Nela", owner),
      await give("Von Mara", outsider),
      await give("Auch von Mara", outsider),
    ];
    const rows = await list(toni);
    expect(rows.map((row) => [row.title, row.from, row.fromKind])).toEqual(
      expect.arrayContaining([
        ["Von Nela", owner.handle, "human"],
        ["Von Mara", outsider.handle, "human"],
        ["Auch von Mara", outsider.handle, "human"],
      ]),
    );
    expect(
      waitingCards(rows, hours(base))
        .map(({ rows }) => rows.length)
        .sort(),
    ).toEqual([1, 2]);
    // Handed back, it comes from the one who returned it.
    await callOp(ctx(toni), "task.decline", { id: first.num });
    expect((await list(owner)).map((row) => row.from)).toEqual([toni.handle]);
  });

  it("tells the person who created a task which colleague finished it", async () => {
    const task = await callOp(ctx(owner), "task.create", {
      title: "Angebot prüfen",
      assignee: toni.handle,
    });
    const own = await callOp(ctx(owner), "task.create", { title: "Eigenes" });
    await callOp(ctx(toni, 1), "task.status", {
      id: task.num,
      status: "done",
      note: "Geprüft, passt.",
    });
    await callOp(ctx(owner, 1), "task.status", { id: own.num, status: "done" });
    const { pulse } = await callOp(ctx(owner, 2), "prime", {});
    expect(pulse.completedByAgents).toEqual([]);
    expect(pulse.completedByPeople).toMatchObject([
      { num: task.num, byHandle: toni.handle, byName: toni.name },
    ]);
    // Projectless work between two people is nobody else's news.
    expect(
      (await callOp(ctx(outsider, 2), "prime", {})).pulse.completedByPeople,
    ).toBeUndefined();
  });

  it("bundles one sender's assignments, however far apart, and leaves the rest alone", async () => {
    const give = (title: string, at: number, by = owner, extra = {}) =>
      callOp(ctx(by, at), "task.create", {
        title,
        assignee: toni.handle,
        ...extra,
      });
    const single = await give("Rechnung stellen", 0);
    const [alone] = await list(toni);
    // One assignment is the ordinary task card.
    expect(alone.card).toBe(`task:${single.id}`);
    await give("Vertrag lesen", 5, owner, { dueOn: "2027-06-01" });
    await give("Logo wählen", 9, owner, { options: ["A", "B"] });
    await give("Raum buchen", 9, outsider);
    const pile = waitingCards(await list(toni, 9), hours(base + 9));
    expect(
      pile.map((card) => [
        card.rows[0].from,
        isAssignmentsCard(card.key),
        card.rows.length,
      ]),
    ).toEqual(
      expect.arrayContaining([
        [owner.handle, true, 2],
        [owner.handle, false, 2],
        [outsider.handle, false, 1],
      ]),
    );
    expect(pile).toHaveLength(3);

    // One of them goes back on its own; the other is a single card again.
    await callOp(ctx(toni, 10), "task.decline", {
      id: single.num,
      reason: "Macht Mara.",
    });
    const rest = await list(toni, 10);
    expect(rest.filter((row) => isAssignmentsCard(row.card))).toEqual([]);
    // The returned one says why: it is never bundled at the sender.
    const back = (await list(owner, 10)).filter((row) => row.commentId);
    expect(back.map((row) => row.card)).toEqual([`task:${single.id}`]);
  });

  it("never bundles a sleeping assignment with an awake one", () => {
    const row = (id: string, snoozedUntil: string | null = null) => ({
      id,
      kind: "assigned",
      task: Number(id),
      from: "nela",
      createdAt: start.toISOString(),
      card: `task:${id}`,
      role: "blocker" as const,
      snoozedUntil,
    });
    const later = hours(5).toISOString();
    const cards = groupBursts(
      [
        row("1"),
        row("2", later),
        row("3", later),
        row("4", hours(-1).toISOString()),
      ],
      start,
    ).map(({ card }) => card);
    expect(cards).toEqual([
      "assigned:nela",
      `assigned:nela:${later}`,
      `assigned:nela:${later}`,
      "assigned:nela",
    ]);
  });
});

describe("what the agent's manual says about answers", () => {
  it("lists them with the command that works, also for one that expired", async () => {
    const answered = await ask(0, "Welche Farbe?");
    const expired = await ask(0, "Welche Schrift?");
    await callOp(ctx(owner, 0.5), "request.answer", {
      id: answered.id,
      reply: "CSV",
    });
    const { manual = "" } = await prime(2);
    const commands = [...manual.matchAll(/`zack request ack (\S+) (\w+)`/g)];
    expect(commands.map(([, id, outcome]) => [id, outcome]).sort()).toEqual(
      [
        [answered.id, "answered"],
        [expired.id, "fallback"],
      ].sort(),
    );
    expect(manual).toContain("no answer in time, so: Ich nehme CSV.");
    expect(manual).not.toContain("(below");
    // Each named command does what it says.
    for (const [, id, outcome] of commands)
      await callOp(ctx(agent, 2), "request.ack", { id, outcome } as {
        id: string;
        outcome: "answered";
      });
    await expect(
      callOp(ctx(agent, 2), "request.ack", {
        id: expired.id,
        outcome: "answered",
      }),
    ).rejects.toThrow(`zack request ack ${expired.id} fallback`);
  });

  it("keeps five of them and its size beside a long team page", () => {
    const items = Array.from({ length: manualItems }, (_, i) => ({
      question: `Frage ${i} ${"x".repeat(200)}`,
      answer: `Antwort ${i} ${"y".repeat(200)}`,
      command: `zack request ack 00000000-0000-4000-8000-00000000000${i} answered`,
    }));
    const manual = renderManual({
      handle: "exporter",
      person: { name: "Nela Flock", handle: "nela" },
      now: start,
      tz: "Europe/Berlin",
      has: () => true,
      hasField: () => true,
      areas: new Set(["wiki", "runner"]),
      team: {
        title: "Für Agents",
        slug: "fuer-agenten",
        text: "Regel. ".repeat(900),
        more: true,
        updatedAt: start.toISOString(),
        updatedBy: "nela",
        links: [],
      },
      tasks: Array.from({ length: 20 }, (_, i) => ({
        num: i + 1,
        title: "Eine Aufgabe mit einem langen Titel ".repeat(3),
        status: "doing",
        project: null,
        blocker: null,
        stand: null,
      })),
      moreTasks: false,
      waiting: 0,
      answers: 18,
      handoffs: 0,
      items,
      open: [],
      projects: [],
    });
    expect(Buffer.byteLength(manual)).toBeLessThanOrEqual(manualBytes);
    for (const { command } of items) expect(manual).toContain(command);
    expect(manual).toContain("- 13 more: `zack request list`");
  });

  it("prints a takeover's and an expired question's outcome with the way to confirm it", () => {
    const row = {
      id: "r1",
      state: "fallback",
      question: { question: "Welche Farbe?", fallback: "Ich nehme Blau." },
    };
    expect(formatResult("request.wait", row)).toContain(
      "Ich nehme Blau.\nAfter applying the fallback: zack request ack r1 fallback",
    );
    expect(
      formatResult("request.wait", {
        ...row,
        state: "answered",
        action: { where: "Portal" },
        answer: "Erledigt",
      }),
    ).toContain("Erledigt\nAfter applying the answer:");
  });
});

it("keeps an answer in the brief once the session that asked can no longer get it", async () => {
  const { db } = database;
  await db
    .insert(schema.oauthClient)
    .values({ id: "endings", clientId: "endings", redirectUris: [] })
    .onConflictDoNothing();
  const [connection] = await db
    .insert(schema.agentConnection)
    .values({
      clientId: "endings",
      ownerId: owner.id,
      agentId: agent.id,
      scopes: ["zack:work"],
      issuedAt: hours(base).toISOString(),
    })
    .returning();
  const [session] = await db
    .insert(schema.harnessSession)
    .values({
      connectionId: connection.id,
      harness: "codex",
      session: "asks",
      machine: "box",
      state: "idle",
      lastSeen: hours(base).toISOString(),
    })
    .returning();
  const subject = crypto.randomUUID();
  await db.insert(schema.sessionSubject).values({
    agentId: agent.id,
    sessionId: session.id,
    subject,
    condition: "filed",
  });
  const elsewhere = async () =>
    (await filedElsewhere(ctx(agent, 1), [subject])).has(subject);
  const become = (state: string) =>
    db
      .update(schema.harnessSession)
      .set({ state })
      .where(eq(schema.harnessSession.id, session.id));
  expect(await elsewhere()).toBe(true);
  for (const state of ["retired", "replacing", "ended"]) {
    await become(state);
    expect(await elsewhere(), state).toBe(false);
  }
  await become("busy");
  expect(await elsewhere()).toBe(true);
  await db
    .update(schema.agentConnection)
    .set({ revokedAt: hours(base).toISOString() })
    .where(eq(schema.agentConnection.id, connection.id));
  expect(await elsewhere()).toBe(false);
});
