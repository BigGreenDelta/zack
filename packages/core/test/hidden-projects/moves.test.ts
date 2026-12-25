import { sql } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { mayHear } from "../../src/acl/identity.ts";
import { createTestDb, hideProjects } from "../../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  OpError,
  type OpInput,
  type OpName,
  schema as s,
} from "../../src/index.ts";

// Boss owns the workspace, Fee is in Founders and Team, Tom only in Team.
describe.skipIf(process.env.ZACK_ACL === "always")("moves", () => {
  let database: Awaited<ReturnType<typeof createTestDb>>;
  const people = {} as Record<"boss" | "fee" | "tom" | "robo" | "aide", Actor>;
  let step = 0;
  const ctx = (actor: Actor): OpContext => ({
    db: database.db,
    actor,
    via: actor.kind === "agent" ? "mcp" : "ui",
    now: new Date(Date.parse("2026-06-10T09:00:00Z") + step++ * 1000),
    tz: "Europe/Berlin",
  });
  const op = <N extends OpName>(actor: Actor, name: N, input: OpInput<N>) =>
    callOp(ctx(actor), name, input);
  const code = (promise: Promise<unknown>) =>
    promise.then(
      () => "done",
      (error) => {
        if (error instanceof OpError) return error.code;
        throw error;
      },
    );
  const yes = <T extends object>(input: T) =>
    ({ ...input, openToEveryone: true }) as T;

  beforeAll(async () => {
    database = await createTestDb();
    await hideProjects(database.db);
    const add = async (
      handle: keyof typeof people,
      more: Partial<typeof s.actor.$inferInsert> = {},
    ) => {
      [people[handle]] = await database.db
        .insert(s.actor)
        .values({ kind: "human", handle, name: handle, ...more })
        .returning();
    };
    await add("boss", { role: "owner" });
    await add("fee");
    await add("tom");
    await add("robo", { kind: "agent", ownerId: people.boss.id });
    await add("aide", { kind: "agent", ownerId: people.fee.id });
    for (const [group, ...members] of [
      ["Founders", "fee"],
      ["Team", "fee", "tom"],
    ]) {
      await op(people.boss, "group.create", { name: group });
      for (const person of members)
        await op(people.boss, "group.member", { group, person, member: true });
    }
  }, 300_000);
  afterAll(() => database.close());

  const make = (slug: string, parent?: string) =>
    op(people.boss, "project.create", { slug, name: slug, parent });
  const open = async (slug: string) => {
    await make(slug);
    for (const [group, level] of [
      ["Everyone", "edit"],
      ["Founders", "admin"],
    ] as const)
      await op(
        people.boss,
        "group.project",
        yes({ group, project: slug, level }),
      );
  };
  const closed = async (slug: string, group = "Founders") => {
    await make(slug);
    await op(people.boss, "group.project", {
      group,
      project: slug,
      level: "admin",
    });
  };
  const task = async (project: string, title: string) =>
    (
      (await op(people.boss, "task.create", {
        title,
        project,
        status: "todo",
      })) as { num: number }
    ).num;
  const tomReads = async (title: string) =>
    JSON.stringify(await op(people.tom, "task.list", {})).includes(title);
  const last = async (name: string) => {
    const entry = (await op(people.boss, "history.list", { limit: 50 })).find(
      (item) => item.op === name,
    );
    if (!entry) throw new Error(`No ${name} in the history.`);
    return { id: entry.id };
  };

  it("asks before the undo of an undo shows a closed project's content", async () => {
    const { boss, fee } = people;
    await closed("amber");
    await open("beach");
    await task("amber", "Quarz");
    await op(
      boss,
      "project.delete",
      yes({ slug: "amber", content: "move", target: "beach" } as const),
    );
    expect(await tomReads("Quarz")).toBe(true);
    await op(boss, "history.revert", await last("project.delete"));
    expect(await tomReads("Quarz")).toBe(false);
    const undo = await last("history.revert");
    expect(await code(op(fee, "history.revert", undo))).toBe("forbidden");
    expect(await code(op(fee, "history.revert", yes(undo)))).toBe("forbidden");
    const error = await op(boss, "history.revert", undo).catch((e) => e);
    expect(error.code).toBe("conflict");
    expect(error.message).toBe(
      "This would make content of amber (deleted) visible to everyone.",
    );
    expect(await tomReads("Quarz")).toBe(false);
    await op(boss, "history.revert", yes(undo));
    expect(await tomReads("Quarz")).toBe(true);
  });

  it("asks before an undo takes content back out of a closed project", async () => {
    const { boss, fee } = people;
    await closed("cedar");
    await open("dune");
    await task("dune", "Basalt");
    await op(boss, "project.delete", {
      slug: "dune",
      content: "move",
      target: "cedar",
    });
    expect(await tomReads("Basalt")).toBe(false);
    const entry = await last("project.delete");
    expect(await code(op(fee, "history.revert", entry))).toBe("forbidden");
    expect(await code(op(boss, "history.revert", entry))).toBe("conflict");
    expect(await tomReads("Basalt")).toBe(false);
    await op(boss, "history.revert", yes(entry));
    expect(await tomReads("Basalt")).toBe(true);
  });

  it("asks before any operation moves a row out of closed projects", async () => {
    const { boss, fee } = people;
    await closed("elm");
    await closed("fjord", "Team");
    await open("grove");
    const id = await task("elm", "Granit");
    // From one closed project to another, and into one: as before.
    await op(fee, "task.update", { id, project: "fjord" });
    await op(fee, "task.update", { id, project: "elm" });
    const out = { id, project: "grove" };
    expect(await code(op(fee, "task.update", out))).toBe("forbidden");
    expect(await code(op(boss, "task.update", out))).toBe("conflict");
    expect(await code(op(boss, "task.update", { id, project: null }))).toBe(
      "conflict",
    );
    await op(boss, "task.update", yes(out));
    expect(await tomReads("Granit")).toBe(true);
    await op(fee, "task.update", { id, project: "elm" });
    for (const [slug, project] of [
      ["inside", "elm"],
      ["outside", "grove"],
    ])
      await op(boss, "doc.create", { slug, title: slug, project });
    const page = { slug: "inside", project: "grove" };
    expect(await code(op(boss, "doc.move", page))).toBe("conflict");
    // A flag that is not a plain yes is still an unknown field.
    expect(
      await code(
        op(boss, "task.update", { id, openToEveryone: false } as never),
      ),
    ).toBe("validation");
  });

  it("lets an Admin undo a new address, and asks only for what really opens", async () => {
    const { boss, fee } = people;
    await closed("heron");
    await closed("ibis");
    const asset = await op(boss, "asset.create", {
      kind: "produkt",
      title: "Feldspat",
      project: "ibis",
    });
    const win = (sentence: string) =>
      op(fee, "win.add", { sentence, of: "project:heron" });
    const wins = async (actor: Actor, of?: string) =>
      (await op(actor, "win.list", { of })).map(({ sentence }) => sentence);
    await win("Glimmer");
    await op(fee, "link.add", {
      from: `asset:${asset.id}`,
      to: "project:heron",
      label: "belongs to",
    });
    await op(fee, "project.update", { slug: "heron", newSlug: "egret" });
    const later = await op(fee, "win.add", {
      sentence: "Later",
      of: "project:egret",
    });
    const rename = await last("project.update");
    await op(fee, "history.revert", rename);
    expect(await wins(fee, "project:heron")).toEqual(
      expect.arrayContaining(["Glimmer", "Later"]),
    );
    expect(await op(fee, "link.list", { of: "project:heron" })).toHaveLength(1);
    // And the undo of the undo, by the owner, without a question.
    await op(boss, "history.revert", await last("history.revert"));
    expect(await wins(fee, "project:egret")).toHaveLength(2);
    expect(await wins(people.tom)).toEqual([]);

    // The old address belongs to an open project now: a win that goes back to
    // it leaves the closed ones for good.
    await op(fee, "project.update", { slug: "egret", newSlug: "heron" });
    await op(fee, "win.update", { id: later.id, of: "project:ibis" });
    const back = await last("win.update");
    await op(fee, "project.update", { slug: "heron", newSlug: "crane" });
    await op(boss, "project.create", { slug: "heron", name: "Another" });
    const share = { group: "Everyone", project: "heron", level: "edit" };
    await op(boss, "group.project", yes(share) as never);
    expect(await code(op(fee, "history.revert", back))).toBe("forbidden");
    const error = await op(boss, "history.revert", back).catch((e) => e);
    expect(error.message).toBe(
      "This would make content of ibis visible to everyone.",
    );
    // To an address that nobody has, it would belong to nothing.
    const away = { id: later.id, of: null };
    expect(await code(op(fee, "win.update", away))).toBe("forbidden");
    expect(await code(op(boss, "win.update", away))).toBe("conflict");
    expect(await wins(people.tom)).toEqual([]);
  });

  it("watches every table that has a project", async () => {
    const { rows } = (await database.db.execute(sql`
      select table_name as name from information_schema.columns c
      where table_schema = 'public' and column_name in ('project_id', 'task_id', 'doc_id', 'idea_id', 'asset_id')
        and table_name not like 'ours_%'
        and not exists (select 1 from pg_trigger where tgname = 'acl_opened' and tgrelid = ('public.' || quote_ident(table_name))::regclass)
      group by 1 order by 1`)) as unknown as { rows: { name: string }[] };
    // A person's own bookkeeping; a proposal is its meeting's, not the target's.
    expect(rows.map(({ name }) => name)).toEqual([
      "agent_signal",
      "doc_pin",
      "harness_session",
      "inbox_item",
      "meeting_proposal",
      "relay_message",
      "time_favourite",
      "worker_delivery",
    ]);
  });

  it("leaves a move that changes who sees a project to the owner", async () => {
    const { boss, fee, aide, robo } = people;
    await closed("harbor");
    await closed("inlet", "Team");
    await closed("jetty");
    await open("lagoon");
    await open("mesa");
    await make("kiosk", "lagoon");
    await make("deep", "harbor");
    // Tom would see it, or would lose it.
    for (const [slug, parent] of [
      ["deep", "inlet"],
      ["kiosk", "harbor"],
    ]) {
      for (const actor of [fee, aide, robo]) {
        const error = await op(actor, "project.update", { slug, parent }).catch(
          (e) => e,
        );
        expect(error.code, `${actor.handle} moves ${slug}`).toBe("forbidden");
        // No agent has Admin, but the owner's agent does what it did before.
        expect(error.message).toBe(
          actor === aide
            ? `This needs the level Admin in ${slug}.`
            : `Only a workspace owner may change who sees ${slug}.`,
        );
      }
    }
    // The same people see it afterwards.
    await op(fee, "project.update", { slug: "deep", parent: "jetty" });
    await op(fee, "project.update", { slug: "kiosk", parent: "mesa" });
    await op(boss, "project.update", { slug: "deep", parent: "inlet" });
    await op(boss, "project.update", { slug: "kiosk", parent: "harbor" });
    // Nor by undoing what the owner did.
    expect(
      await code(op(fee, "history.revert", await last("project.update"))),
    ).toBe("forbidden");
  });

  it("lists a disabled person while in a group, so they can be taken out", async () => {
    const { boss, tom } = people;
    const listed = async () =>
      (await op(boss, "group.list", {})).people.find(
        ({ handle }) => handle === "tom",
      );
    expect(await listed()).toMatchObject({ disabled: false });
    await database.db
      .update(s.actor)
      .set({ disabledAt: "2026-06-10T09:00:00Z" })
      .where(sql`id = ${tom.id}`);
    try {
      expect(await listed()).toMatchObject({ name: "tom", disabled: true });
      const team = { group: "Team", person: "tom" };
      await op(boss, "group.member", { ...team, member: false });
      expect(await listed()).toBeUndefined();
    } finally {
      await database.db
        .update(s.actor)
        .set({ disabledAt: null })
        .where(sql`id = ${tom.id}`);
      await op(boss, "group.member", {
        group: "Team",
        person: "tom",
        member: true,
      });
    }
  });

  it("keeps group entries from the owner's agents", async () => {
    const { boss, robo } = people;
    await op(boss, "group.create", { name: "Guests" });
    const entry = await last("group.create");
    const groups = async (context: OpContext) =>
      (await callOp(context, "history.list", { limit: 200 })).filter((item) =>
        item.op.startsWith("group."),
      ).length;
    expect(await groups(ctx(boss))).toBeGreaterThan(0);
    // The owner's own token counts as the owner.
    expect(await groups({ ...ctx(boss), via: "api" })).toBeGreaterThan(0);
    expect(await groups(ctx(robo))).toBe(0);
    expect(await groups({ ...ctx(boss), via: "slack" })).toBe(0);
    expect(await groups({ ...ctx(boss), connectionId: robo.id })).toBe(0);
    expect(await code(op(robo, "history.revert", entry))).toBe("not_found");
    const brief = await op(robo, "prime", { since: "2026-01-01T00:00:00Z" });
    expect(JSON.stringify(brief)).not.toContain("group.");
    const event = { id: entry.id, op: "group.create", audience: [boss.id] };
    expect(await mayHear(ctx(boss), event)).toBe(true);
    expect(await mayHear(ctx(robo), event)).toBe(false);
  });
});
