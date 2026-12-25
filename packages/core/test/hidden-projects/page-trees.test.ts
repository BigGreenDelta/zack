import { sql } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { mayHear } from "../../src/acl/identity.ts";
import {
  type Actor,
  callOp,
  EventBus,
  invokeOpWithEvents,
  type LiveEvent,
  type OpContext,
  OpError,
  type OpInput,
  type OpName,
  schema as s,
} from "../../src/index.ts";
import { realRules } from "../any-db.ts";

// Boss owns the workspace, Fee is in Founders and Team, Tom only in Team.
describe.skipIf(process.env.ZACK_ACL === "always")("page trees", () => {
  let database: Awaited<ReturnType<typeof realRules>>;
  const people = {} as Record<"boss" | "fee" | "tom" | "aide", Actor>;
  let step = 0;
  const ctx = (actor: Actor): OpContext => ({
    db: database.db,
    actor,
    via: actor.kind === "agent" ? "mcp" : "ui",
    now: new Date(Date.parse("2026-06-10T09:00:00Z") + step++ * 1000),
  });
  const op = <N extends OpName>(actor: Actor, name: N, input: OpInput<N>) =>
    callOp(ctx(actor), name, input);
  const move = async (actor: Actor, input: OpInput<"doc.move">) =>
    (await invokeOpWithEvents(ctx(actor), "doc.move", input)).events?.[0] ?? "";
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
  const make = async (
    slug: string,
    levels: Record<string, "view" | "edit" | "admin">,
  ) => {
    await op(people.boss, "project.create", { slug, name: slug });
    for (const [group, level] of Object.entries(levels))
      await op(
        people.boss,
        "group.project",
        yes({ group, project: slug, level }),
      );
  };
  const tree = async (prefix: string, project: string | null) => {
    for (const [slug, place] of [
      [prefix, { project }],
      [`${prefix}-a`, { parent: prefix }],
      [`${prefix}-b`, { parent: `${prefix}-a` }],
      [`${prefix}-c`, { parent: `${prefix}-b` }],
    ] as const)
      await op(people.boss, "doc.create", { slug, title: slug, ...place });
    await op(people.boss, "doc.archive", { slug: `${prefix}-c` });
  };
  /** The pages of a tree this person can read, with their projects. */
  const seen = async (actor: Actor, prefix: string) =>
    (await op(actor, "doc.list", { archived: true, limit: 500 }))
      .filter(({ slug }) => slug.startsWith(prefix))
      .map(({ project }) => project);
  const all = (project: string | null) => Array(4).fill(project);

  beforeAll(async () => {
    database = await realRules();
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
    await add("aide", { kind: "agent", ownerId: people.fee.id });
    for (const [group, ...members] of [
      ["Founders", "fee"],
      ["Team", "fee", "tom"],
    ]) {
      await op(people.boss, "group.create", { name: group });
      for (const person of members)
        await op(people.boss, "group.member", { group, person, member: true });
    }
    await make("vault", { Founders: "edit" });
    await make("cellar", { Founders: "edit" });
    await make("shed", { Team: "edit" });
    await make("shelf", { Founders: "edit", Team: "view" });
    await make("yard", { Everyone: "edit" });
    await make("safe", {});
  }, 300_000);
  afterAll(() => database?.close());

  it("needs the level Edit in the old and in the new project", async () => {
    const { boss, fee, tom } = people;
    await tree("pa", "shelf");
    // Tom only reads the shelf, and does not know the vault.
    expect(await code(move(tom, { slug: "pa", project: "shed" }))).toBe(
      "forbidden",
    );
    await tree("pb", "shed");
    expect(await code(move(tom, { slug: "pb", project: "shelf" }))).toBe(
      "forbidden",
    );
    expect(await code(move(tom, { slug: "pb", project: "vault" }))).toBe(
      "not_found",
    );
    expect(await code(move(tom, { slug: "pb", parent: "pa" }))).toBe(
      "forbidden",
    );
    expect(await seen(boss, "pa")).toEqual(all("shelf"));
    expect(await seen(boss, "pb")).toEqual(all("shed"));
    await tree("pc", "vault");
    expect(await code(move(tom, { slug: "pc", project: "shed" }))).toBe(
      "not_found",
    );
    // An agent never moves a published page, whatever its person may do.
    expect(
      await code(move(people.aide, { slug: "pc", project: "cellar" })),
    ).toBe("forbidden");
    await move(fee, { slug: "pc", project: "cellar" });
    expect(await seen(fee, "pc")).toEqual(all("cellar"));
  });

  it("lists every page a person may see, and says which ones went away", async () => {
    const { boss, tom } = people;
    const list = (actor: Actor, known?: string) =>
      op(actor, "doc.tree", { known });
    await tree("na", "shed");
    await tree("nb", "vault");
    const before = await list(tom);
    const slugs = before.pages?.map(({ slug }) => slug);
    expect(slugs).toEqual(expect.arrayContaining(["na", "na-a", "na-b"]));
    expect(slugs?.filter((slug) => slug.startsWith("nb"))).toEqual([]);
    expect((await list(boss)).pages?.map(({ slug }) => slug)).toContain("nb");
    const id = before.pages?.find(({ slug }) => slug === "na-b")?.id;
    await op(boss, "doc.move", { slug: "na-b", parent: "nb" });
    const after = await list(tom, before.stamp);
    // Whole again or only the difference: the page is not in it.
    expect(after.pages ? [id] : after.gone).toEqual([id]);
    expect(JSON.stringify([after.pages, after.changed])).not.toContain(id);
  });

  it("shows and hides the whole tree with its project, the undo too", async () => {
    const { boss, fee, tom } = people;
    await tree("qa", "vault");
    expect(await seen(tom, "qa")).toEqual([]);
    const event = await move(fee, { slug: "qa", project: "shed" });
    expect(await seen(tom, "qa")).toEqual(all("shed"));
    // The entry names a project Tom cannot see.
    expect(
      (await op(tom, "history.list", { limit: 200 })).map(({ id }) => id),
    ).not.toContain(event);
    expect(await code(op(tom, "history.revert", { id: event }))).toBe(
      "not_found",
    );
    await op(fee, "history.revert", { id: event });
    expect(await seen(tom, "qa")).toEqual([]);
    expect(await seen(boss, "qa")).toEqual(all("vault"));
  });

  it("tells those who lose a page to look again, and nothing else", async () => {
    const { boss, fee, tom } = people;
    await tree("ta", "shed");
    const bus = new EventBus();
    const heard: LiveEvent[] = [];
    bus.subscribe((event) => heard.push(event));
    const signals = async <N extends OpName>(name: N, input: OpInput<N>) => {
      heard.length = 0;
      const { events } = await invokeOpWithEvents(
        { ...ctx(boss), bus },
        name,
        input,
      );
      return {
        event: events?.[0] ?? "",
        again: heard.filter(({ op }) => op === "doc.changed"),
      };
    };
    const lookAgain = {
      entity: "doc",
      id: "",
      op: "doc.changed",
      actorId: null,
      audience: [tom.id],
    };
    const hidden = await signals("doc.move", { slug: "ta", project: "vault" });
    expect(hidden.again).toEqual([lookAgain]);
    expect(await mayHear(ctx(tom), lookAgain)).toBe(true);
    // An agent has no tree on a screen, and can have fewer projects than people.
    expect(await mayHear(ctx(people.aide), lookAgain)).toBe(false);
    // Fee still sees it; between hidden projects Tom has nothing to lose.
    expect(
      (await signals("doc.move", { slug: "ta", project: "cellar" })).again,
    ).toEqual([]);
    const shown = await signals("doc.move", { slug: "ta", project: "shed" });
    expect(shown.again).toEqual([]);
    expect(await seen(tom, "ta")).toEqual(all("shed"));
    // The undo hides it again.
    expect(
      (await signals("history.revert", { id: shown.event })).again,
    ).toEqual([lookAgain]);
    expect(await seen(tom, "ta")).toEqual([]);
    expect(await seen(fee, "ta")).toEqual(all("cellar"));
  });

  it("opens a closed tree to everyone only with the owner's second yes", async () => {
    const { boss, fee, tom } = people;
    await tree("ra", "vault");
    for (const place of [{ project: "yard" }, { project: null }]) {
      const out = { slug: "ra", ...place };
      expect(await code(move(fee, out))).toBe("forbidden");
      expect(await code(move(boss, out))).toBe("conflict");
      expect(await seen(tom, "ra")).toEqual([]);
      const event = await move(boss, yes(out));
      expect(await seen(tom, "ra")).toEqual(all(place.project));
      // Back into the closed project anybody with Edit there may take it.
      await op(fee, "history.revert", { id: event });
      expect(await seen(tom, "ra")).toEqual([]);
    }
  });

  it("asks again before an undo opens a page made in the closed project", async () => {
    const { boss, fee, tom } = people;
    await tree("sa", "yard");
    const event = await move(fee, { slug: "sa", project: "vault" });
    await op(fee, "doc.create", { slug: "sa-new", title: "x", parent: "sa" });
    expect(await code(op(fee, "history.revert", { id: event }))).toBe(
      "forbidden",
    );
    expect(await code(op(boss, "history.revert", { id: event }))).toBe(
      "conflict",
    );
    expect(await seen(tom, "sa")).toEqual([]);
    await op(boss, "history.revert", yes({ id: event }));
    expect(await seen(tom, "sa")).toEqual([...all("yard"), "yard"]);
  });

  it("knows before the move whether other people can read the pages then", async () => {
    const { boss, fee, tom } = people;
    await tree("ua", "vault");
    const ask = async (actor: Actor, project: string | null, slug = "ua") => {
      const { pages, ...rest } = (await op(actor, "doc.move", {
        slug,
        project,
        dryRun: true,
      })) as Record<string, unknown>;
      return [pages, rest.readersChange, rest.forEveryone];
    };
    expect(await ask(fee, "cellar")).toEqual([4, false, false]);
    expect(await ask(fee, "shed")).toEqual([4, true, false]);
    expect(await ask(boss, "safe")).toEqual([4, true, false]);
    expect(await ask(boss, "yard")).toEqual([4, true, true]);
    expect(await ask(boss, null)).toEqual([4, true, true]);
    expect(await ask(boss, "vault")).toEqual([1, false, false]);
    await tree("ub", "yard");
    expect(await ask(fee, null, "ub")).toEqual([4, false, true]);
    expect(await ask(fee, "vault", "ub")).toEqual([4, true, false]);
    // What the caller may not know stays unknown.
    expect(await code(ask(tom, "shed"))).toBe("not_found");
    expect(await code(ask(tom, "vault", "ub"))).toBe("not_found");
    expect(await seen(boss, "ua")).toEqual(all("vault"));
  });

  it("moves 1,400 pages with many links in a few seconds, and back", async () => {
    const { boss, fee } = people;
    const [{ id }] = await Promise.all([
      op(boss, "doc.create", { slug: "big", title: "big", project: "vault" }),
    ]);
    const count = 1400;
    const body = `${"Some words about seeds and soil. ".repeat(120)}`;
    await database.db.execute(sql`insert into doc (slug, title, body_md, parent_id, project_id, updated_by, created_by)
      select 'big-' || n, 'Page ' || n, ${body}::text || '[next](/wiki/big-' || n % ${count}::int + 1 || ')', ${id}, p.id, ${boss.id}, ${boss.id}
      from generate_series(1, ${count}::int) n, project p where p.slug = 'vault'`);
    // Three levels: forty chapters, the rest below them.
    await database.db.execute(sql`update doc set parent_id = c.id from doc c
      where doc.slug ~ '^big-[0-9]+$' and substring(doc.slug, 5)::int > 40 and c.slug = 'big-' || substring(doc.slug, 5)::int % 40 + 1`);
    await database.db.execute(sql`insert into doc_link (from_doc_id, target_kind, raw_target, target_doc_id)
      select a.id, 'doc', b.slug, b.id from doc a join generate_series(1, 8) k on true
      join doc b on b.slug = 'big-' || (substring(a.slug, 5)::int * 7 + k * 31) % ${count}::int + 1 where a.slug ~ '^big-[0-9]+$'`);
    // Some pages have a past: each entry follows its page to the new project.
    await database.db.execute(sql`insert into event (actor_id, via, op, entity, entity_id, after, changes, summary, at)
      select ${boss.id}, 'api', 'doc.update', 'doc', d.id, to_jsonb(d), jsonb_build_array(jsonb_build_object('entity', 'doc', 'id', d.id, 'before', null, 'after', jsonb_build_object('id', d.id, 'projectId', d.project_id, 'bodyMd', d.body_md))), 'x', now()
      from doc d where d.slug ~ '^big-1[0-9][0-9]$'`);
    const time = async (work: () => Promise<unknown>) => {
      const start = performance.now();
      await work();
      return Math.round(performance.now() - start);
    };
    let event = "";
    const there = await time(async () => {
      event = await move(fee, { slug: "big", project: "shed" });
    });
    const inside = async (slug: string) =>
      Number(
        (
          await database.db
            .select({ total: sql`count(*)` })
            .from(s.doc)
            .innerJoin(s.project, sql`${s.project.id} = ${s.doc.projectId}`)
            .where(sql`${s.doc.slug} ~ '^big' and ${s.project.slug} = ${slug}`)
        )[0].total,
      );
    expect(await inside("shed")).toBe(count + 1);
    const back = await time(() => op(fee, "history.revert", { id: event }));
    expect(await inside("vault")).toBe(count + 1);
    const ask = await time(() =>
      op(fee, "doc.move", { slug: "big", project: "shed", dryRun: true }),
    );
    console.log(
      `1,401 pages: move ${there} ms, undo ${back} ms, ask ${ask} ms`,
    );
    expect(Math.max(there, back)).toBeLessThan(15_000);
  }, 120_000);
});
