import { readFile } from "node:fs/promises";
import { eq, sql } from "drizzle-orm";
import type { AnyPgColumn, AnyPgTable } from "drizzle-orm/pg-core";
import { afterAll, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { readAs } from "../../src/acl/identity.ts";
import { unknown } from "../../src/acl/install.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  type OpInput,
  type OpName,
  schema as s,
} from "../../src/index.ts";
import { realRules } from "../any-db.ts";

/**
 * Something the caller cannot see names what the caller deletes. It may not
 * stop the deletion, not be told of, and not be open to more people after it.
 *
 * Boss owns the workspace. Fee has the project heron, Ann has vault. What is
 * in no project, everyone sees.
 */
let database: Awaited<ReturnType<typeof realRules>>;
const people = {} as Record<"boss" | "fee" | "ann", Actor>;
const projects = {} as Record<"heron" | "vault", string>;
let step = 0;
const ctx = (actor: Actor): OpContext => ({
  db: database.db,
  actor,
  via: "ui",
  now: new Date(Date.parse("2026-06-10T09:00:00Z") + step++ * 1000),
  tz: "Europe/Berlin",
});
const op = <N extends OpName>(actor: Actor, name: N, input: OpInput<N>) =>
  callOp(ctx(actor), name, input);
const secret = "Glimmer";

/** Groups are set with the full role, also where the tests run with ZACK_ACL=always. */
const setUp = async (run: () => Promise<unknown>) => {
  vi.stubEnv("ZACK_ACL", undefined);
  await run().finally(() => vi.unstubAllEnvs());
};
const share = (slug: string, group: string) =>
  setUp(async () => {
    await op(people.boss, "project.create", { slug, name: slug });
    await op(people.boss, "group.project", {
      group,
      project: slug,
      level: "admin",
    });
  });

beforeAll(async () => {
  database = await realRules();
  for (const handle of ["boss", "fee", "ann"] as const)
    [people[handle]] = await database.db
      .insert(s.actor)
      .values({
        kind: "human",
        handle,
        name: handle,
        role: handle === "boss" ? "owner" : "member",
      })
      .returning();
  for (const [group, person, slug] of [
    ["Birds", "fee", "heron"],
    ["Money", "ann", "vault"],
  ] as const) {
    await setUp(async () => {
      await op(people.boss, "group.create", { name: group });
      await op(people.boss, "group.member", { group, person, member: true });
    });
    await share(slug, group);
    const [row] = await database.db
      .select()
      .from(s.project)
      .where(eq(s.project.slug, slug));
    projects[slug] = row.id;
  }
}, 300_000);
afterAll(() => database.close());
beforeEach(() => database.db.delete(s.win));

type Table = AnyPgTable & { id: AnyPgColumn };
const rowOf = async (table: Table, id: string) =>
  (await database.db.select().from(table).where(eq(table.id, id)))[0] as
    | s.Snapshot
    | undefined;
const history = (actor: Actor) => op(actor, "history.list", { limit: 200 });
const last = async (actor: Actor, name: string) => {
  const entry = (await history(actor)).find((item) => item.op === name);
  if (!entry) throw new Error(`No ${name} in the history.`);
  return { id: entry.id };
};
/** The owner's entry about what the caller could not see. */
const unseenEntry = async (name: string) => {
  const entry = (await history(people.boss)).find(
    (item) =>
      item.op === name &&
      item.summary === "Moved what else named a deleted record.",
  );
  if (!entry) throw new Error(`No entry of ${name} about the unseen.`);
  return { id: entry.id };
};
const reads = (actor: Actor, table: Table) =>
  readAs(ctx(actor), async (db) =>
    JSON.stringify(await db.select().from(table)),
  );

const make = {
  source: async (projectId: string | null = null) =>
    (
      await database.db
        .insert(s.source)
        .values({
          kind: "transcript",
          title: "Call",
          text: "Call",
          occurredAt: "2026-06-10T09:00:00Z",
          status: "ready",
          createdBy: people.fee.id,
          projectId,
        })
        .returning()
    )[0].id,
  task: async (projectId: string | null, more: object = {}) =>
    (
      await database.db
        .insert(s.task)
        .values({
          title: projectId === projects.vault ? secret : "Open",
          projectId,
          creatorId: people.boss.id,
          status: "todo",
          ...more,
        })
        .returning()
    )[0],
  idea: async (projectId: string | null, more: object = {}) =>
    (
      await database.db
        .insert(s.idea)
        .values({
          title: projectId === projects.vault ? secret : "Open",
          projectId,
          creatorId: people.boss.id,
          ...more,
        })
        .returning()
    )[0],
  win: async (more: object) =>
    (
      await database.db
        .insert(s.win)
        .values({
          sentence: `${secret} win`,
          kind: "meilenstein",
          at: "2026-06-10",
          createdBy: people.boss.id,
          textBy: people.boss.id,
          of: "project:vault",
          ...more,
        })
        .returning()
    )[0].id,
  suggestion: async (sourceId: string, of = "project:vault") => {
    const [row] = await database.db
      .insert(s.portfolioSuggestion)
      .values({
        authorId: people.boss.id,
        recipientId: people.ann.id,
        op: "win.add",
        input: { sentence: secret, of },
        base: {},
        title: secret,
        preview: secret,
        sourceId,
      })
      .returning();
    const [card] = await database.db
      .insert(s.inboxItem)
      .values({
        actorId: people.ann.id,
        kind: "suggestion",
        title: secret,
        portfolioSuggestionId: row.id,
      } as never)
      .returning();
    return { id: row.id, card: card.id };
  },
  routine: async (more: object) =>
    (
      await database.db
        .insert(s.routine)
        .values({
          title: secret,
          projectId: projects.vault,
          assigneeId: people.ann.id,
          time: "09:00",
          anchor: "2026-06-10",
          scheduledAfter: "2026-06-10T09:00:00Z",
          scheduledBy: people.boss.id,
          createdBy: people.boss.id,
          textBy: people.boss.id,
          ...more,
        })
        .returning()
    )[0].id,
  timeline: async (more: object) =>
    (
      await database.db
        .insert(s.timelineEntry)
        .values({
          title: secret,
          projectId: projects.vault,
          kind: "note",
          at: "2026-06-10T09:00:00Z",
          actorId: people.boss.id,
          ...more,
        })
        .returning()
    )[0].id,
};

/**
 * Fee deletes. Each unseen row loses the field, or is gone when it is null
 * here. The answer and Fee's history say nothing; both undone, all is back.
 */
async function deletes<N extends OpName>(
  name: N,
  input: OpInput<N>,
  unseen: [Table, string, string | null][],
) {
  const { boss, fee, ann } = people;
  const before = await Promise.all(
    unseen.map(([table, id]) => rowOf(table, id)),
  );
  const annRead = await Promise.all(unseen.map(([table]) => reads(ann, table)));
  for (const [table, id] of unseen)
    expect(await reads(fee, table)).not.toContain(id);
  const answers = [await op(fee, name, { ...input, dryRun: true } as never)];
  answers.push(await op(fee, name, input));
  const entry = await last(fee, name);
  const told = JSON.stringify([answers, await history(fee)]);
  for (const [at, [table, id, field]] of unseen.entries()) {
    expect(told).not.toContain(id);
    const row = await rowOf(table, id);
    if (field) expect(row).toMatchObject({ id, [field]: null });
    else expect(row).toBeUndefined();
    expect(await reads(fee, table)).not.toContain(id);
    if (!annRead[at].includes(id))
      expect(await reads(ann, table)).not.toContain(id);
  }
  const rest = await unseenEntry(name);
  await op(fee, "history.revert", entry);
  await op(boss, "history.revert", rest);
  for (const [at, [table, id]] of unseen.entries())
    expect(await rowOf(table, id)).toEqual(before[at]);
}

it("deletes a source that unseen ideas, suggestions, tasks and events name", async () => {
  const id = await make.source();
  const sourceId = id;
  const suggestion = await make.suggestion(id);
  await deletes("source.delete", { id }, [
    [s.idea, (await make.idea(projects.vault, { sourceId })).id, "sourceId"],
    [s.portfolioSuggestion, suggestion.id, "sourceId"],
    [s.task, (await make.task(projects.vault, { sourceId })).id, "sourceId"],
    [s.timelineEntry, await make.timeline({ sourceId }), "sourceId"],
    [s.win, await make.win({ sourceId }), "sourceId"],
  ]);
});

it("removes what would open with a source of a closed project", async () => {
  const id = await make.source(projects.heron);
  const suggestion = await make.suggestion(id);
  await deletes("source.delete", { id }, [
    [s.portfolioSuggestion, suggestion.id, null],
    [s.timelineEntry, await make.timeline({ sourceId: id }), null],
    [s.win, await make.win({ sourceId: id }), null],
  ]);
  // Its card in the inbox went and came back with it.
  expect(await rowOf(s.inboxItem, suggestion.card)).toMatchObject({
    portfolioSuggestionId: suggestion.id,
  });
});

it("keeps what the caller sees for the caller to decide", async () => {
  const id = await make.source();
  const task = await make.task(null, { sourceId: id });
  await make.task(projects.vault, { sourceId: id });
  await expect(op(people.fee, "source.delete", { id })).rejects.toThrow(
    `Tasks still reference this source. 1 tasks (Z-${task.num}).`,
  );
});

it("undoes the creation of a contact that an unseen win names", async () => {
  const { boss, fee } = people;
  for (const project of [undefined, "heron"]) {
    const asset = await op(fee, "asset.create", {
      kind: "produkt",
      title: "Kim",
      project,
    });
    const created = await last(fee, "asset.create");
    const win = await make.win({ contactId: asset.id });
    const before = await rowOf(s.win, win);
    await op(fee, "history.revert", created);
    // In heron nobody but the owner could read it before.
    if (project) expect(await rowOf(s.win, win)).toBeUndefined();
    else expect(await rowOf(s.win, win)).toMatchObject({ contactId: null });
    expect(JSON.stringify(await history(fee))).not.toContain(win);
    const rest = await unseenEntry("history.revert");
    await op(fee, "history.revert", await last(fee, "history.revert"));
    await op(boss, "history.revert", rest);
    expect(await rowOf(s.win, win)).toEqual(before);
  }
});

it("undoes the creation of a source and of a task that unseen records name", async () => {
  const { fee } = people;
  const { id } = await op(fee, "source.ingest", {
    kind: "manual",
    title: "Notes",
    text: "Notes",
    extract: "agent",
  });
  const created = await last(fee, "source.ingest");
  const win = await make.win({ sourceId: id });
  const idea = await make.idea(projects.vault, { sourceId: id });
  await op(fee, "history.revert", created);
  expect(await rowOf(s.source, id)).toBeUndefined();
  expect(await rowOf(s.win, win)).toMatchObject({ sourceId: null });
  expect(await rowOf(s.idea, idea.id)).toMatchObject({ sourceId: null });

  const task = await op(fee, "task.create", { title: "Open" });
  const made = await last(fee, "task.create");
  const other = await make.task(projects.vault);
  const [link] = await database.db
    .insert(s.taskLink)
    .values({
      fromId: other.id,
      toId: task.id,
      kind: "blocks",
      createdBy: people.boss.id,
    })
    .returning();
  await op(fee, "history.revert", made);
  expect(await rowOf(s.taskLink, link.id)).toBeUndefined();
  expect(JSON.stringify(await history(fee))).not.toContain(link.id);
});

it("deletes a task that unseen links, events and routines name", async () => {
  const task = await make.task(null, { status: "trash" });
  const other = await make.task(projects.vault);
  const [link] = await database.db
    .insert(s.taskLink)
    .values({
      fromId: task.id,
      toId: other.id,
      kind: "blocks",
      createdBy: people.boss.id,
    })
    .returning();
  const [run] = await database.db
    .insert(s.routineRun)
    .values({
      routineId: await make.routine({}),
      scheduledOn: "2026-06-10",
      taskId: task.id,
    })
    .returning();
  await deletes("task.delete", { id: task.num } as never, [
    [s.taskLink, link.id, null],
    [s.timelineEntry, await make.timeline({ taskId: task.id }), "taskId"],
    [s.routineRun, run.id, "taskId"],
  ]);
});

it("deletes an idea, a playbook, a page and an asset that unseen records name", async () => {
  const { boss, fee } = people;
  const archivedAt = "2026-06-10T09:00:00Z";
  const idea = await make.idea(null, { archivedAt });
  await deletes("idea.delete", { id: idea.num } as never, [
    [
      s.task,
      (await make.task(projects.vault, { ideaId: idea.id })).id,
      "ideaId",
    ],
  ]);

  const [builtIn] = await database.db.select().from(s.playbook).limit(1);
  const [playbook] = await database.db
    .insert(s.playbook)
    .values({
      ...builtIn,
      id: undefined,
      slug: "walk",
      builtIn: false,
      archivedAt,
    })
    .returning();
  const hidden = await make.idea(projects.vault);
  const experiment = await op(boss, "experiment.create", {
    idea: hidden.num,
    playbook: builtIn.slug,
  } as never);
  const experimentId = experiment.experiment.id;
  await database.db
    .update(s.experiment)
    .set({ playbookId: playbook.id })
    .where(eq(s.experiment.id, experimentId));
  await deletes("playbook.delete", { slug: "walk" }, [
    [s.experiment, experimentId, "playbookId"],
  ]);

  const page = await op(fee, "doc.create", { slug: "steps", title: "Steps" });
  await op(fee, "doc.archive", { slug: "steps" });
  const playbookDocId = (page as { id: string }).id;
  await deletes("doc.delete", { slug: "steps" }, [
    [
      s.task,
      (await make.task(projects.vault, { playbookDocId })).id,
      "playbookDocId",
    ],
    [s.routine, await make.routine({ playbookDocId }), "playbookDocId"],
  ]);

  const { id } = await op(fee, "asset.create", {
    kind: "produkt",
    title: "Perch",
  });
  await op(fee, "asset.archive", { id });
  await deletes("asset.delete", { id }, [
    [s.routine, await make.routine({ assetId: id }), "assetId"],
  ]);
});

it("deletes a project that an unseen idea became", async () => {
  await op(people.fee, "project.create", {
    slug: "nest",
    name: "nest",
    parent: "heron",
  });
  const [nest] = await database.db
    .select()
    .from(s.project)
    .where(eq(s.project.slug, "nest"));
  const idea = await make.idea(projects.vault, { promotedProjectId: nest.id });
  await deletes("project.delete", { slug: "nest" }, [
    [s.idea, idea.id, "promotedProjectId"],
  ]);
});

// It hangs on two things, and Boss sees both. Without the one, whoever has
// only the other could read it.
it("refuses the owner a deletion that would show a win to somebody else", async () => {
  const { boss, fee, ann } = people;
  await share("crane", "Birds");
  const asset = async (project: string, title: string) =>
    (await op(boss, "asset.create", { kind: "produkt", title, project })).id;
  const contactId = await asset("vault", "Kim");
  const perch = await asset("heron", "Perch");
  await op(boss, "asset.archive", { id: perch });
  const sourceId = await make.source(projects.heron);
  const cases = [
    ["project.delete", { slug: "crane" }, { of: "project:crane", contactId }],
    [
      "project.delete",
      { slug: "crane", content: "delete" },
      { of: "project:crane", contactId },
    ],
    ["asset.delete", { id: perch }, { contactId: perch }],
    ["asset.delete", { id: perch }, { of: `asset:${perch}`, contactId }],
    ["source.delete", { id: sourceId }, { sourceId }],
  ] as const;
  for (const [name, input, ends] of cases) {
    const win = await make.win(ends);
    const before = await rowOf(s.win, win);
    for (const dryRun of [true, false]) {
      const refused = op(boss, name, { ...input, dryRun } as never);
      // Without "content" the author's own question comes first.
      if (name === "project.delete" && !("content" in input))
        await expect(refused).rejects.toThrow("Choose what to do");
      else
        await expect(refused).rejects.toThrow(
          new RegExp(
            `^This would show content to people who cannot see it now\\. Move it .*: 1 wins \\(${win}\\)\\.$`,
          ),
        );
    }
    expect(await rowOf(s.win, win)).toEqual(before);
    for (const actor of [fee, ann])
      expect(await reads(actor, s.win)).not.toContain(secret);
    await database.db.delete(s.win);
  }

  // Nobody new could read these: one was read by everyone who sees its other
  // end, one belongs to a contact that stays with the same people.
  const open = await op(fee, "asset.create", { kind: "kontakt", title: "Lee" });
  await op(fee, "asset.archive", { id: open.id });
  const kept = await make.win({ contactId: open.id });
  await op(boss, "asset.delete", { id: open.id });
  expect(await rowOf(s.win, kept)).toMatchObject({ contactId: null });
  const same = await make.win({ of: "project:crane", contactId: perch });
  // Moving is the owner's choice, and what the sentence offers.
  const moved = await make.win({ of: "project:crane", contactId });
  await op(boss, "project.delete", {
    slug: "crane",
    content: "move",
    target: "heron",
  });
  for (const id of [same, moved])
    expect(await rowOf(s.win, id)).toMatchObject({ of: "project:heron" });
  // So is removing the win first.
  await database.db.delete(s.win);
  const gone = await make.win({ contactId: perch });
  await op(boss, "win.remove", { id: gone });
  await op(boss, "asset.delete", { id: perch });
  await database.db.delete(s.win);
});

// Nobody can tell any more whose it was, so nobody else reads the entry either.
it("does not show a suggestion for a project that is gone", async () => {
  const { boss, fee, ann } = people;
  for (const [slug, projectId] of [
    ["mint", null],
    ["sage", projects.heron],
  ] as const) {
    await share(slug, "Money");
    const id = await make.source(projectId);
    const suggestion = await make.suggestion(id, `project:${slug}`);
    // Dismissed, it stays when its project goes.
    await database.db
      .update(s.portfolioSuggestion)
      .set({ resolvedAt: "2026-06-10T09:00:00Z" })
      .where(eq(s.portfolioSuggestion.id, suggestion.id));
    await op(ann, "project.delete", { slug, content: "delete" });
    const before = await rowOf(s.portfolioSuggestion, suggestion.id);
    expect(before).toMatchObject({ sourceId: id });
    const unread = async () => {
      expect(await reads(fee, s.portfolioSuggestion)).not.toContain(secret);
      const told = JSON.stringify(await history(fee));
      expect(told).not.toContain(suggestion.id);
      expect(told).not.toContain(secret);
    };
    await unread();
    await op(fee, "source.delete", { id });
    const row = await rowOf(s.portfolioSuggestion, suggestion.id);
    // Let go, or removed with the source of a closed project.
    if (projectId) expect(row).toBeUndefined();
    else expect(row).toMatchObject({ sourceId: null });
    await unread();
    // Nor what the owner does with that entry.
    const rest = await unseenEntry("source.delete");
    await op(fee, "history.revert", await last(fee, "source.delete"));
    await op(boss, "history.revert", rest);
    expect(await rowOf(s.portfolioSuggestion, suggestion.id)).toEqual(before);
    await unread();
  }
});

/** Fee has the project; what is in it also hangs on something of vault. */
it("deletes a project with an unseen event in it", async () => {
  const inside = async (slug: string) => {
    await op(people.fee, "project.create", {
      slug,
      name: slug,
      parent: "heron",
    });
    const [row] = await database.db
      .select()
      .from(s.project)
      .where(eq(s.project.slug, slug));
    return row.id;
  };
  const taskId = (await make.task(projects.vault)).id;
  for (const content of [undefined, "delete"] as const) {
    const slug = `lake-${content ?? "empty"}`;
    const projectId = await inside(slug);
    // Ann could read it once it hangs on the task alone.
    await deletes("project.delete", { slug, content }, [
      [s.timelineEntry, await make.timeline({ projectId, taskId }), null],
    ]);
  }

  // Moved, all of it follows as what Fee sees does.
  const projectId = await inside("pond");
  const ideaId = (await make.idea(projects.vault)).id;
  const entry = await make.timeline({ projectId, taskId });
  const task = await make.task(projectId, { ideaId, title: secret });
  const before = [
    await rowOf(s.timelineEntry, entry),
    await rowOf(s.task, task.id),
  ];
  expect(await reads(people.fee, s.task)).not.toContain(secret);

  // On its own Ann could read the task, and a whole task is not removed.
  for (const dryRun of [true, false])
    await expect(
      op(people.fee, "project.delete", {
        slug: "pond",
        content: "delete",
        dryRun,
      }),
    ).rejects.toThrow("Other records depend on this change.");

  const move = { slug: "pond", content: "move", target: "heron" } as const;
  const answers = [
    await op(people.fee, "project.delete", { ...move, dryRun: true }),
    await op(people.fee, "project.delete", move),
  ];
  const told = JSON.stringify([answers, await history(people.fee)]);
  for (const id of [entry, task.id]) expect(told).not.toContain(id);
  expect(await rowOf(s.timelineEntry, entry)).toMatchObject({
    projectId: projects.heron,
    taskId,
  });
  expect(await rowOf(s.task, task.id)).toMatchObject({
    projectId: projects.heron,
    ideaId,
  });
  for (const actor of [people.fee, people.ann]) {
    expect(await reads(actor, s.task)).not.toContain(task.id);
    expect(await reads(actor, s.timelineEntry)).not.toContain(entry);
  }
  const rest = await unseenEntry("project.delete");
  await op(
    people.fee,
    "history.revert",
    await last(people.fee, "project.delete"),
  );
  await op(people.boss, "history.revert", rest);
  expect([
    await rowOf(s.timelineEntry, entry),
    await rowOf(s.task, task.id),
  ]).toEqual(before);
});

/** One entry of the history whose first record is the suggestion. */
it("does not show an entry that names a project or an asset that is gone", async () => {
  const { boss, fee, ann } = people;
  const told = async (actor: Actor) =>
    JSON.stringify([
      await history(actor),
      await op(actor, "history.list", { query: secret }),
      await reads(actor, s.event),
    ]);
  const cases = ["project", "asset"] as const;
  for (const kind of cases) {
    const slug = `fern-${kind}`;
    await share(slug, "Money");
    const asset = await op(ann, "asset.create", {
      kind: "produkt",
      title: "Pot",
      project: slug,
    });
    const { id } = await make.suggestion(
      await make.source(),
      kind === "asset" ? `asset:${asset.id}` : `project:${slug}`,
    );
    await op(ann, "suggestion.dismiss", { id });
    const dismissed = await last(ann, "suggestion.dismiss");
    await op(ann, "asset.archive", { id: asset.id });
    await op(ann, "asset.delete", { id: asset.id });
    if (kind === "project") await op(ann, "project.delete", { slug });
    expect(await told(fee)).not.toContain(id);
    // What Ann could read of it, she still can.
    expect(await history(ann)).toContainEqual(
      expect.objectContaining(dismissed),
    );
    if (kind === "project")
      expect((await last(ann, "project.delete")).id).toBeTruthy();

    // The suggestion is out of sight for her now; the owner opens it again.
    await op(boss, "history.revert", dismissed);
    const [entry] = await history(boss);
    expect(entry).toMatchObject({ op: "history.revert" });
    expect(await told(boss)).toContain(entry.id);
    for (const actor of [fee, ann])
      expect(await told(actor)).not.toContain(entry.id);
    await op(boss, "history.revert", { id: entry.id });
    for (const actor of [fee, ann])
      expect(await told(actor)).not.toContain((await history(boss))[0].id);
  }

  // Entries from before the mark get it once, and no others do.
  const marked = sql`acl_projects @> ${`{${unknown}}`}::uuid[]`;
  const marks = async () =>
    (await database.db.select({ id: s.event.id }).from(s.event).where(marked))
      .map(({ id }) => id)
      .sort();
  const before = await marks();
  await database.db.execute(
    sql`update event set acl_projects = array_remove(acl_projects, ${unknown}::uuid) where entity = 'portfolio_suggestion' and summary not like 'Moved what else%'`,
  );
  expect((await marks()).length).toBeLessThan(before.length);
  await database.db.execute(
    sql.raw(
      await readFile(
        new URL(
          "../../src/db/migrations-ours/0008_history_gone.sql",
          import.meta.url,
        ),
        "utf8",
      ),
    ),
  );
  expect(await marks()).toEqual(before);
});

/** A deletion that names the gone project itself says whose it was. */
it("keeps an entry readable that deletes or renames what it names", async () => {
  const { boss, fee, ann } = people;
  await share("moss", "Money");
  const asset = await op(ann, "asset.create", {
    kind: "produkt",
    title: "Pot",
    project: "moss",
  });
  const about = [
    await make.suggestion(await make.source(), "project:moss"),
    await make.suggestion(await make.source(), `asset:${asset.id}`),
  ];
  await op(ann, "project.update", { slug: "moss", newSlug: "lichen" } as never);
  const renamed = await last(ann, "project.update");
  await op(ann, "asset.archive", { id: asset.id });
  await op(boss, "asset.delete", { id: asset.id });
  await op(boss, "project.delete", { slug: "lichen", content: "delete" });
  const removed = await last(boss, "project.delete");
  for (const { id } of [renamed, removed]) {
    expect(JSON.stringify(await history(ann))).toContain(id);
    expect(JSON.stringify(await history(fee))).not.toContain(id);
  }
  expect(await rowOf(s.portfolioSuggestion, about[0].id)).toBeUndefined();
});

it("says in the preview which level or whose yes a deletion needs", async () => {
  const { boss, fee, ann } = people;
  await share("reed", "Money");
  // Fee only views reed; everyone sees what the group Birds has in it.
  await setUp(() =>
    op(boss, "group.project", {
      group: "Birds",
      project: "reed",
      level: "view",
    }),
  );
  const refused = async <N extends OpName>(
    actor: Actor,
    name: N,
    input: OpInput<N>,
    message: string,
  ) => {
    for (const dryRun of [true, false])
      await expect(
        op(actor, name, { ...input, dryRun } as never),
      ).rejects.toThrow(message);
  };
  const [reed] = await database.db
    .select()
    .from(s.project)
    .where(eq(s.project.slug, "reed"));
  // The source is everyone's, the idea made from it is in reed.
  const id = await make.source();
  await make.idea(reed.id, { sourceId: id });
  await refused(
    fee,
    "source.delete",
    { id },
    "This needs the level Edit in its project.",
  );
  await op(ann, "source.delete", { id, dryRun: true });

  // Its subproject would follow heron, which other people see.
  await op(fee, "project.create", {
    slug: "marsh",
    name: "marsh",
    parent: "heron",
  });
  await share("dune", "Birds");
  await op(fee, "project.create", {
    slug: "dune-a",
    name: "dune-a",
    parent: "dune",
  });
  await setUp(() =>
    op(boss, "group.project", {
      group: "Money",
      project: "dune",
      level: "view",
    }),
  );
  await refused(
    fee,
    "project.delete",
    { slug: "dune", content: "move", target: "heron" },
    "Only a workspace owner may change who sees dune-a.",
  );
  await op(boss, "project.delete", {
    slug: "dune",
    content: "move",
    target: "heron",
    dryRun: true,
  });
});
