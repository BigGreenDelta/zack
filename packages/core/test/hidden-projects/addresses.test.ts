import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { readAs } from "../../src/acl/identity.ts";
import { createTestDb, hideProjects } from "../../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  type OpInput,
  type OpName,
  schema as s,
} from "../../src/index.ts";

/**
 * Wins and connections hold a project's address as text. One that also hangs
 * on a second project is seen by whoever sees both. When the address changes
 * or goes, it may not open to those who see only one of them.
 *
 * Boss owns the workspace. Fee has the projects heron and egret, Ann has vault.
 */
describe.skipIf(process.env.ZACK_ACL === "always")("addresses", () => {
  let database: Awaited<ReturnType<typeof createTestDb>>;
  const people = {} as Record<"boss" | "fee" | "ann", Actor>;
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

  beforeAll(async () => {
    database = await createTestDb();
    await hideProjects(database.db);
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
    for (const [group, person] of [
      ["Birds", "fee"],
      ["Money", "ann"],
    ]) {
      await op(people.boss, "group.create", { name: group });
      await op(people.boss, "group.member", { group, person, member: true });
    }
    await make("vault", "Money");
  }, 300_000);
  afterAll(() => database.close());

  const make = async (slug: string, group: string) => {
    await op(people.boss, "project.create", { slug, name: slug });
    await op(people.boss, "group.project", {
      group,
      project: slug,
      level: "admin",
    });
  };
  /** A win and a connection on both projects, and one win on the first only. */
  const both = async (slug: string) => {
    const { boss, fee } = people;
    const ware = await op(boss, "asset.create", {
      kind: "produkt",
      title: "Ware",
      project: "vault",
    });
    const of = `project:${slug}`;
    const win = await op(boss, "win.add", {
      sentence: `${secret} win`,
      of,
    });
    await database.db
      .update(s.win)
      .set({ contactId: ware.id })
      .where(eq(s.win.id, win.id));
    // That entry does not know the second project.
    await database.db.delete(s.event).where(eq(s.event.entityId, win.id));
    const link = await op(boss, "link.add", {
      from: `asset:${ware.id}`,
      to: of,
      label: `${secret} link`,
    });
    const own = await op(fee, "win.add", { sentence: "Plain", of });
    return { win: win.id, link: link.id, own: own.id };
  };
  /** All that this person's own rights let them read of wins and connections. */
  const reads = (actor: Actor) =>
    readAs(ctx(actor), async (db) =>
      JSON.stringify([
        await db.select().from(s.win),
        await db.select().from(s.portfolioLink),
      ]),
    );
  const at = async (ids: { win: string; link: string }) => {
    const [win] = await database.db
      .select()
      .from(s.win)
      .where(eq(s.win.id, ids.win));
    const [link] = await database.db
      .select()
      .from(s.portfolioLink)
      .where(eq(s.portfolioLink.id, ids.link));
    return [win?.of, link?.to];
  };
  const unseen = async () => {
    for (const actor of [people.fee, people.ann])
      expect(await reads(actor), actor.handle).not.toContain(secret);
  };
  const history = async (actor: Actor) =>
    op(actor, "history.list", { limit: 200 });
  const last = async (actor: Actor, name: string) => {
    const entry = (await history(actor)).find((item) => item.op === name);
    if (!entry) throw new Error(`No ${name} in the history.`);
    return { id: entry.id };
  };

  beforeEach(async () => {
    await database.db.delete(s.portfolioLink);
    await database.db.delete(s.win);
    await database.db.delete(s.source);
    await database.db.execute(sql`delete from project where slug <> 'vault'`);
    await make("heron", "Birds");
  });

  it("takes along what the caller of a rename cannot see, also in its undo", async () => {
    const { boss, fee } = people;
    const ids = await both("heron");
    await database.db.insert(s.relayMessage).values({
      channel: "project:heron",
      senderId: boss.id,
      body: "Chat",
    });
    await unseen();
    const chats = async () =>
      (await database.db.select().from(s.relayMessage)).map(
        ({ channel }) => channel,
      );
    const answer = await op(fee, "project.update", {
      slug: "heron",
      newSlug: "egret",
    });
    expect(JSON.stringify(answer)).not.toContain(secret);
    await unseen();
    expect(await at(ids)).toEqual(["project:egret", "project:egret"]);
    expect(await reads(fee)).toContain("Plain");
    expect(await chats()).toEqual(["project:egret"]);
    // Fee's history has the rename and Fee's own win, and nothing of the rest.
    const entry = await last(fee, "project.update");
    const [{ changes }] = await database.db
      .select()
      .from(s.event)
      .where(eq(s.event.id, entry.id));
    expect(changes.map(({ id }) => id)).toContain(ids.own);
    expect(JSON.stringify(changes)).not.toContain(secret);

    await op(fee, "history.revert", entry);
    await unseen();
    expect(await at(ids)).toEqual(["project:heron", "project:heron"]);
    expect(await chats()).toEqual(["project:heron"]);
    await op(boss, "history.revert", await last(boss, "history.revert"));
    await unseen();
    expect(await at(ids)).toEqual(["project:egret", "project:egret"]);
  });

  it("takes it along when the content of a deleted project moves", async () => {
    const { boss, fee } = people;
    const ids = await both("heron");
    await make("crane", "Birds");
    const answer = await op(fee, "project.delete", {
      slug: "heron",
      content: "move",
      target: "crane",
    });
    expect(answer.moved).toContainEqual({
      kind: "win",
      count: 1,
      examples: [ids.own],
    });
    expect(answer.moved.map(({ kind }) => kind)).not.toContain(
      "portfolio_link",
    );
    await unseen();
    expect(await at(ids)).toEqual(["project:crane", "project:crane"]);
    // An entry of its own, for those who see both projects. Undone after the
    // deletion, it puts them back.
    expect(JSON.stringify(await history(fee))).not.toContain(ids.link);
    const entry = (await history(boss)).find(
      (item) => item.op === "project.delete" && item.entityId === ids.link,
    );
    await op(fee, "history.revert", await last(fee, "project.delete"));
    await unseen();
    await op(boss, "history.revert", { id: entry?.id as string });
    await unseen();
    expect(await at(ids)).toEqual(["project:heron", "project:heron"]);
  });

  it("removes the unseen connections of a deleted project", async () => {
    const { boss, fee } = people;
    const ids = await both("heron");
    await op(boss, "win.remove", { id: ids.win });
    await op(boss, "win.remove", { id: ids.own });
    await database.db.delete(s.win);
    const answer = await op(fee, "project.delete", {
      slug: "heron",
      content: "delete",
    });
    expect(JSON.stringify(answer)).not.toContain(ids.link);
    await unseen();
    expect(await at(ids)).toEqual([undefined, undefined]);
    expect(JSON.stringify(await history(fee))).not.toContain(ids.link);
  });

  it("removes them too when the creation of a project is undone", async () => {
    const { fee } = people;
    await op(fee, "project.create", {
      slug: "nest",
      name: "nest",
      parent: "heron",
    });
    const entry = await last(fee, "project.create");
    const ids = await both("nest");
    await database.db.delete(s.win);
    await op(fee, "history.revert", entry);
    await unseen();
    expect(await at(ids)).toEqual([undefined, undefined]);
  });

  /** The entry about what the caller of the deletion could not see. */
  const unseenEntry = async (name: string, id: string) => {
    const entry = (await history(people.boss)).find(
      (item) => item.op === name && item.entityId === id,
    );
    if (!entry) throw new Error(`No entry about ${id}.`);
    return { id: entry.id };
  };
  const winRow = async (id: string) =>
    (await database.db.select().from(s.win).where(eq(s.win.id, id)))[0];
  const area = (name: "asse" | "ideas", enabled: boolean) =>
    database.db
      .update(s.workspaceArea)
      .set({ enabled })
      .where(eq(s.workspaceArea.area, name));

  it("removes the unseen wins of a deleted project, and the owner can undo it", async () => {
    const { boss, fee } = people;
    const ids = await both("heron");
    await database.db.delete(s.win).where(eq(s.win.id, ids.own));
    const answer = await op(fee, "project.delete", {
      slug: "heron",
      content: "delete",
    });
    expect(JSON.stringify(answer)).not.toContain(ids.win);
    await unseen();
    expect(await winRow(ids.win)).toBeUndefined();
    expect(JSON.stringify(await history(fee))).not.toContain(ids.win);
    const entry = await unseenEntry("project.delete", ids.link);
    await op(fee, "history.revert", await last(fee, "project.delete"));
    await op(boss, "history.revert", entry);
    await unseen();
    expect(await at(ids)).toEqual(["project:heron", "project:heron"]);
  });

  it("removes them too when the creation of a project is undone, wins included", async () => {
    const { fee } = people;
    await op(fee, "project.create", {
      slug: "nest",
      name: "nest",
      parent: "heron",
    });
    const entry = await last(fee, "project.create");
    const ids = await both("nest");
    await database.db.delete(s.win).where(eq(s.win.id, ids.own));
    await op(fee, "history.revert", entry);
    await unseen();
    expect(await at(ids)).toEqual([undefined, undefined]);
  });

  it.each(["asse", "ideas"] as const)(
    "deletes a project while %s is off, and does not tell what hung on it",
    async (name) => {
      const { boss, fee } = people;
      const idea = await op(boss, "idea.create", {
        title: "Idea",
        project: "vault",
      });
      const link = await op(boss, "link.add", {
        from: `idea:${idea.id}`,
        to: "project:heron",
        label: secret,
      });
      await area(name, false);
      try {
        const answer = await op(fee, "project.delete", {
          slug: "heron",
          content: "delete",
        });
        expect(JSON.stringify(answer)).not.toContain(link.id);
      } finally {
        await area(name, true);
      }
      expect(await database.db.select().from(s.portfolioLink)).toEqual([]);
      expect(JSON.stringify(await history(fee))).not.toContain(link.id);
      await unseenEntry("project.delete", link.id);
    },
  );

  it("deletes a contact that an unseen win names", async () => {
    const { boss, fee } = people;
    const gone = async (id: string) => {
      await op(fee, "asset.archive", { id });
      const answer = await op(fee, "asset.delete", { id });
      expect(answer.moved).toEqual([]);
      expect(await reads(fee)).not.toContain(secret);
    };
    const win = async (contactId: string) => {
      const { id } = await op(boss, "win.add", {
        sentence: `${secret} win`,
        of: "project:vault",
      });
      await database.db
        .update(s.win)
        .set({ contactId })
        .where(eq(s.win.id, id));
      return { id };
    };
    // Everyone knows this contact: Ann reads the win before and after.
    const open = await op(fee, "asset.create", {
      kind: "kontakt",
      title: "Kim",
    });
    const kept = await win(open.id);
    expect(await reads(people.ann)).toContain(secret);
    await gone(open.id);
    expect(await winRow(kept.id)).toMatchObject({
      contactId: null,
      of: "project:vault",
    });
    expect(JSON.stringify(await history(fee))).not.toContain(kept.id);
    await unseenEntry("asset.delete", kept.id);
    await database.db.delete(s.win);
    // Only Fee knows this one. Without it, Ann could read the win.
    const closed = await op(fee, "asset.create", {
      kind: "produkt",
      title: "Perch",
      project: "heron",
    });
    const hidden = await win(closed.id);
    await unseen();
    await gone(closed.id);
    await unseen();
    expect(await winRow(hidden.id)).toBeUndefined();
    await unseenEntry("asset.delete", hidden.id);
  });

  it("deletes a project with a source that an unseen win names", async () => {
    const { boss, fee } = people;
    const [heron] = await database.db
      .select()
      .from(s.project)
      .where(eq(s.project.slug, "heron"));
    const [source] = await database.db
      .insert(s.source)
      .values({
        kind: "transcript",
        title: "Call",
        text: "Call",
        occurredAt: "2026-06-10T09:00:00Z",
        status: "ready",
        createdBy: fee.id,
        projectId: heron.id,
      })
      .returning();
    const win = await op(boss, "win.add", {
      sentence: `${secret} win`,
      of: "project:vault",
    });
    await database.db
      .update(s.win)
      .set({ sourceId: source.id })
      .where(eq(s.win.id, win.id));
    await unseen();
    const answer = await op(fee, "project.delete", {
      slug: "heron",
      content: "delete",
    });
    expect(JSON.stringify(answer)).not.toContain(win.id);
    await unseen();
    expect(await winRow(win.id)).toBeUndefined();
    await unseenEntry("project.delete", win.id);
  });

  it("renames a project to an address where old connections were left", async () => {
    const { boss, fee } = people;
    const ids = await both("heron");
    const [link] = await database.db
      .select()
      .from(s.portfolioLink)
      .where(eq(s.portfolioLink.id, ids.link));
    const left = { createdBy: boss.id, to: "project:egret" };
    await database.db.insert(s.portfolioLink).values([
      { ...left, from: link.from, label: link.label },
      { ...left, from: link.from, label: "Another" },
      { ...left, from: "project:heron", label: "Itself" },
    ]);
    await op(fee, "project.update", { slug: "heron", newSlug: "egret" });
    expect(await at(ids)).toEqual(["project:egret", "project:egret"]);
    const labels = (await database.db.select().from(s.portfolioLink)).map(
      ({ label }) => label,
    );
    expect(labels.sort()).toEqual(["Another", link.label]);
  });

  it("removes the unseen connections of an idea whose creation is undone", async () => {
    const { boss, fee } = people;
    const idea = await op(fee, "idea.create", {
      title: "Idea",
      project: "heron",
    });
    const entry = await last(fee, "idea.create");
    await op(boss, "link.add", {
      from: `idea:${idea.id}`,
      to: "project:vault",
      label: secret,
    });
    await unseen();
    await op(fee, "history.revert", entry);
    await unseen();
    expect(await database.db.select().from(s.portfolioLink)).toEqual([]);
  });

  it("keeps digest lines and old imports hidden when the address changes", async () => {
    const { boss, fee, ann } = people;
    await op(boss, "doc.create", {
      slug: "nestbox",
      title: secret,
      project: "heron",
    });
    await op(ann, "doc.create", {
      slug: "ledger",
      title: "Ledger",
      project: "vault",
    });
    const line = (kind: string, ref: string, label: string) => ({
      id: `${kind}:${ref}`,
      kind,
      label,
      ref,
      actionId: ref,
    });
    // Ann has lost heron since this digest was written.
    await database.db.insert(s.memoryDigest).values({
      actorId: ann.id,
      dayBerlin: "2026-06-10",
      lines: [
        line("doc_draft", "nestbox", `Draft ${secret}`),
        line("doc_draft", "ledger", "Draft Ledger"),
        line("dormant_project", "heron", `${secret} sleeps`),
        line("more", "", "2 more"),
      ],
      summaryText: "",
    } as never);
    await database.db.insert(s.memoryImport).values({
      actorId: ann.id,
      label: "Batch",
      stats: {},
      sidecar: [{ doc: "nestbox", text: secret }],
    } as never);
    const lines = () =>
      readAs(ctx(ann), async (db) => {
        const { rows } = (await db.execute(
          sql`select x->>'label' as label from memory_digest, jsonb_array_elements(acl.readable_lines(lines)) x`,
        )) as unknown as { rows: { label: string }[] };
        const batches = await db.select().from(s.memoryImport);
        return [
          ...rows.map(({ label }) => label),
          ...batches.map(({ label }) => label),
        ];
      });
    const open = ["Draft Ledger", "2 more"];
    expect(await lines()).toEqual(open);
    await op(fee, "project.update", { slug: "heron", newSlug: "egret" });
    await op(fee, "doc.update", { slug: "nestbox", newSlug: "birdhouse" });
    await op(ann, "doc.update", { slug: "ledger", newSlug: "accounts" });
    expect(await lines()).toEqual(open);
  });
});
