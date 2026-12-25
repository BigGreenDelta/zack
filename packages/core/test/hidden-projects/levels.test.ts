import { sql } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { everyoneId } from "../../src/db/schema-ours.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  OpError,
  type OpInput,
  type OpName,
  schema as s,
} from "../../src/index.ts";
import * as w from "./world.ts";

// Bo owns the workspace. Fee is in Founders (Admin in both projects), Tom in
// Team (Edit in "regular", nothing in "management").
describe.skipIf(process.env.ZACK_ACL === "always")("levels", () => {
  beforeAll(() => w.createWorld(), 300_000);
  afterAll(() => w.database.close());

  const management = "plan-quarzmond";
  const regular = "plan-kolibriwort";
  const undo = new Error("take back");
  type Call = <N extends OpName>(
    actor: Actor,
    name: N,
    input: OpInput<N>,
    more?: Partial<OpContext>,
  ) => ReturnType<typeof callOp<N>>;
  const inside = (run: (call: Call, tx: OpContext["db"]) => Promise<void>) =>
    w.database.db
      .transaction(async (tx) => {
        await run(
          (actor, name, input, more) =>
            tx.transaction((inner) =>
              callOp({ ...w.ctx(actor), db: inner, ...more }, name, input),
            ) as never,
          tx,
        );
        throw undo;
      })
      .catch((error) => {
        if (error !== undo) throw error;
      });
  const refused = (promise: Promise<unknown>) =>
    promise.then(
      () => "done",
      (error) => {
        if (error instanceof OpError) return `${error.code}: ${error.message}`;
        throw error;
      },
    );
  const set = (
    call: Call,
    who: Actor,
    group: string,
    project: string,
    level: OpInput<"group.project">["level"],
    openToEveryone?: boolean,
  ) => call(who, "group.project", { group, project, level, openToEveryone });
  const levels = async (call: Call, who: Actor) =>
    Object.fromEntries(
      (await call(who, "project.list", {})).map(({ slug, level }) => [
        slug,
        level,
      ]),
    );
  const agentOf = async (tx: OpContext["db"], owner: Actor, handle: string) =>
    (
      await tx
        .insert(s.actor)
        .values({ kind: "agent", handle, name: handle, ownerId: owner.id })
        .returning()
    )[0];

  it("hides a new project until it is shared, and says so", async () => {
    await inside(async (call) => {
      const made = await call(w.boss, "project.create", { name: "Alpaka" });
      expect(made.visibility).toBe(
        "Only the workspace owner sees this project. To share it, the owner gives a group or Everyone a level in it.",
      );
      for (const actor of [w.founder, w.tom, w.agentA])
        expect(await levels(call, actor)).not.toHaveProperty("alpaka");
      const shared = await set(
        call,
        w.boss,
        "Everyone",
        "alpaka",
        "view",
        true,
      );
      expect(shared.visibility).toBe(
        "The workspace owner sees this project, and: Everyone (view).",
      );
      expect(await levels(call, w.tom)).toEqual({
        [regular]: "edit",
        alpaka: "view",
      });
      expect(await levels(call, w.boss)).toEqual({
        [regular]: "admin",
        [management]: "admin",
        alpaka: "admin",
      });
      expect((await call(w.tom, "project.get", { slug: "alpaka" })).level).toBe(
        "view",
      );
    });
  });

  it("gives a person the highest of Everyone and their groups", async () => {
    await inside(async (call) => {
      await set(call, w.boss, "Everyone", regular, "edit", true);
      await set(call, w.boss, "Team", regular, "view");
      expect((await levels(call, w.tom))[regular]).toBe("edit");
      await set(call, w.boss, "Everyone", regular, "view");
      await set(call, w.boss, "Team", regular, "admin");
      expect((await levels(call, w.tom))[regular]).toBe("admin");
      expect((await levels(call, w.founder))[regular]).toBe("admin");
      await set(call, w.boss, "Team", regular, "none");
      expect((await levels(call, w.tom))[regular]).toBe("view");
    });
  });

  it("lets a subproject follow its parent until it has a setting of its own", async () => {
    await inside(async (call) => {
      await set(call, w.boss, "Everyone", regular, "view", true);
      const made = await call(w.founder, "project.create", {
        name: "Inner",
        parent: regular,
      });
      expect(made.visibility).toBe(
        "The workspace owner sees this project, and: Everyone (view), Founders (admin), Team (edit).",
      );
      expect((await levels(call, w.tom)).inner).toBe("edit");
      // Hidden, though its parent is not.
      await set(call, w.boss, "Everyone", "inner", "none");
      expect(await levels(call, w.tom)).not.toHaveProperty("inner");
      expect(await levels(call, w.founder)).not.toHaveProperty("inner");
      // Back to the parent's: Everyone sees it again, so it asks.
      expect(
        await refused(set(call, w.boss, "Everyone", "inner", "parent")),
      ).toContain("conflict: This would make Inner visible to everyone");
      await set(call, w.boss, "Everyone", "inner", "parent", true);
      expect((await levels(call, w.founder)).inner).toBe("admin");
      expect(
        await refused(set(call, w.boss, "Everyone", regular, "parent")),
      ).toContain("validation");
    });
  });

  it("takes none as none in a subproject, and only parent to follow again", async () => {
    await inside(async (call) => {
      for (const [name, parent] of [
        ["Firm", undefined],
        ["Pay", "firm"],
        ["Rent", "firm"],
      ])
        await call(w.boss, "project.create", { name: name as string, parent });
      await set(call, w.boss, "Team", "firm", "edit");
      await set(call, w.boss, "Founders", "firm", "admin");
      const before = await levels(call, w.tom);
      expect(before).toMatchObject({ pay: "edit", rent: "edit" });

      // Without a setting of its own: the first one is none, and replaces the
      // parent's for the other groups too. The answer says so.
      for (const project of ["pay", "rent"])
        expect(await set(call, w.boss, "Team", project, "none")).toMatchObject({
          level: "none",
          visibility: expect.stringContaining("Only the workspace owner"),
          lostAccess: ["Founders"],
        });
      for (const who of [w.tom, w.founder, w.agentB])
        for (const slug of ["pay", "rent"])
          expect(await levels(call, who)).not.toHaveProperty(slug);
      expect(await levels(call, w.tom)).toHaveProperty("firm", "edit");

      // One group of its own, set to none: not back to the parent either.
      expect(await set(call, w.boss, "Founders", "pay", "view")).toMatchObject({
        level: "view",
        lostAccess: [],
      });
      expect(await set(call, w.boss, "Founders", "pay", "none")).toMatchObject({
        level: "none",
        lostAccess: [],
      });
      for (const who of [w.tom, w.founder])
        expect(await levels(call, who)).not.toHaveProperty("pay");
      const rows = (await call(w.boss, "group.list", {})).groups;
      expect(rows[0].projects).toEqual(
        expect.arrayContaining([{ slug: "pay", level: "none" }]),
      );

      // Parent, for whichever group, and the parent's groups are back.
      expect(await set(call, w.boss, "Team", "pay", "parent")).toMatchObject({
        level: "parent",
        lostAccess: [],
      });
      expect((await levels(call, w.tom)).pay).toBe("edit");
      expect((await levels(call, w.founder)).pay).toBe("admin");
      expect(await levels(call, w.tom)).not.toHaveProperty("rent");

      // While another group has a level of its own, the project keeps those.
      await set(call, w.boss, "Founders", "pay", "admin");
      await set(call, w.boss, "Team", "pay", "view");
      expect(await set(call, w.boss, "Team", "pay", "parent")).toMatchObject({
        level: "none",
        lostAccess: [],
      });
      expect(await levels(call, w.tom)).not.toHaveProperty("pay");

      // Everyone counts among those who lose it.
      await set(call, w.boss, "Everyone", "firm", "view", true);
      await set(call, w.boss, "Founders", "pay", "parent", true);
      expect(
        (await set(call, w.boss, "Team", "pay", "view")).lostAccess,
      ).toEqual(["Everyone", "Founders"]);

      // The history names both changes, the one asked for first.
      const [entry] = (
        await call(w.boss, "history.list", { limit: 50 })
      ).filter(
        ({ op, after }) => op === "group.project" && after?.project === "Rent",
      );
      expect([entry.before, entry.after]).toEqual([
        { group: "Team", project: "Rent", level: "parent" },
        { group: "Team", project: "Rent", level: "none" },
      ]);
    });
  });

  it("shows Everyone as a group that nobody can rename, delete or fill", async () => {
    await inside(async (call, tx) => {
      const first = async () =>
        (await call(w.boss, "group.list", {})).groups[0];
      expect(await first()).toEqual({
        id: everyoneId,
        name: "Everyone",
        builtIn: true,
        members: ["boss", "fee", "tom"],
        projects: [],
      });
      await tx.execute(
        sql`update actor set disabled_at = now() where id = ${w.tom.id}`,
      );
      expect((await first()).members).toEqual(["boss", "fee"]);
      for (const [name, input] of [
        ["group.rename", { group: "Everyone", name: "All" }],
        ["group.delete", { group: everyoneId }],
        ["group.member", { group: "everyone", person: "fee", member: false }],
      ] as [OpName, never][])
        expect(await refused(call(w.boss, name, input))).toContain(
          "conflict: Everyone is built in",
        );
      for (const name of ["Everyone", "ALLE"])
        for (const attempt of [
          call(w.boss, "group.create", { name }),
          call(w.boss, "group.rename", { group: "Team", name }),
        ])
          expect(await refused(attempt)).toContain("built-in group");
      expect(
        await refused(set(call, w.boss, "Everyone", regular, "admin")),
      ).toBe("validation: Everyone has Edit at most.");
      // Nor by plain SQL.
      await expect(
        tx.transaction((inner) =>
          inner.execute(
            sql`insert into ours_group_project values (${everyoneId}, ${w.regular.project}, 'admin')`,
          ),
        ),
      ).rejects.toThrow();
    });
  });

  it("says which level is missing and who can give it", async () => {
    await inside(async (call) => {
      await set(call, w.boss, "Team", management, "view");
      const id = w.management.values.number[0] as number;
      const error = await call(w.tom, "task.update", { id, title: "No" }).catch(
        (e) => e,
      );
      expect([error.code, error.message]).toEqual([
        "forbidden",
        "This needs the level Edit in its project.",
      ]);
      expect(error.hint).toContain(
        "An Admin of the project or a workspace owner",
      );
      const rename = { slug: regular, name: "Other" };
      expect(await refused(call(w.tom, "project.update", rename))).toBe(
        "forbidden: This needs the level Admin in Project kolibriwort.",
      );
      const agent = await call(w.agentB, "project.update", rename).catch(
        (e) => e,
      );
      expect(agent.hint).toContain("An agent has Edit at most");
      // Nothing about a project out of sight.
      await set(call, w.boss, "Team", management, "none");
      const hidden = await refused(
        call(w.tom, "project.update", { slug: management, name: "Other" }),
      );
      expect(hidden).toBe(
        (
          await refused(
            call(w.tom, "project.update", { slug: "plan-no", name: "Other" }),
          )
        ).replace("plan-no", management),
      );
    });
  });

  it("keeps the project itself, its fields and its undo for Admin", async () => {
    await inside(async (call) => {
      const last = async (op: string) => {
        const entry = (await call(w.boss, "history.list", { limit: 100 })).find(
          (item) => item.op === op,
        );
        return { id: entry?.id as string };
      };
      await call(w.founder, "project.update", { slug: regular, name: "New" });
      expect(
        await refused(
          call(w.tom, "history.revert", await last("project.update")),
        ),
      ).toContain("This needs the level Admin");
      await call(w.founder, "history.revert", await last("project.update"));
      await call(w.founder, "field.add", {
        project: regular,
        name: "Size",
        kind: "text",
      });
      expect(
        await refused(call(w.tom, "history.revert", await last("field.add"))),
      ).toContain("This needs the level Admin");
      // The value of a field, and the status, are daily work.
      const id = w.regular.values.number[0] as number;
      await call(w.tom, "task.update", { id, customFields: { Size: "L" } });
      await call(w.tom, "project.status", { slug: regular, text: "Fine" });
      // An Admin deletes a subproject and takes it back, an editor neither.
      const inner = await call(w.founder, "project.create", {
        name: "Inner",
        parent: regular,
      });
      expect(
        await refused(
          call(w.tom, "project.create", { name: "Mine", parent: regular }),
        ),
      ).toContain("forbidden: Only a workspace owner can create a project");
      expect(
        await refused(call(w.tom, "project.delete", { slug: inner.slug })),
      ).toContain("This needs the level Admin");
      await call(w.founder, "project.delete", { slug: inner.slug });
      const entry = await last("project.delete");
      expect(await refused(call(w.tom, "history.revert", entry))).toContain(
        "forbidden",
      );
      await call(w.founder, "history.revert", entry);
      expect((await levels(call, w.founder)).inner).toBe("admin");
    });
  });

  it("makes no project on the side for whoever may not", async () => {
    await inside(async (call) => {
      const id = w.regular.values.number[1] as number;
      const promote = {
        id,
        to: "project" as const,
        name: "From the idea",
        slug: "from-idea",
      };
      for (const actor of [w.tom, w.founder, w.agentB])
        expect(await refused(call(actor, "idea.promote", promote))).toMatch(
          /^forbidden/,
        );
      expect(
        (await call(w.boss, "project.list", {})).map(({ slug }) => slug),
      ).not.toContain("from-idea");
      // Both of them may let a client go only from projects they administer.
      const client = await call(w.boss, "client.create", { name: "Acme" });
      await call(w.boss, "project.update", { slug: regular, client: "Acme" });
      expect(
        await refused(
          call(w.tom, "client.delete", {
            client: client.id,
            detachProjects: true,
          }),
        ),
      ).toMatch(/^forbidden/);
    });
  });

  it("gives an agent Edit at most, except the workspace owner's own", async () => {
    await inside(async (call, tx) => {
      const [aide, robo] = [
        await agentOf(tx, w.founder, "aide"),
        await agentOf(tx, w.boss, "robo"),
      ];
      expect(await levels(call, aide)).toEqual({
        [regular]: "edit",
        [management]: "edit",
      });
      const steps: [OpName, never][] = [
        ["project.update", { slug: regular, name: "Other" }],
        ["project.archive", { slug: regular }],
        ["project.restore", { slug: regular }],
        ["project.create", { name: "Mine", parent: regular }],
        ["field.add", { project: regular, name: "Size", kind: "text" }],
      ] as never;
      for (const [name, input] of steps) {
        expect(await refused(call(aide, name, input)), name).toMatch(
          /^forbidden/,
        );
        expect(await refused(call(w.agentB, name, input)), name).toMatch(
          /^forbidden/,
        );
      }
      // The owner's agent does all of it, as before the levels.
      for (const [name, input] of steps)
        expect(await refused(call(robo, name, input)), name).toBe("done");
      expect(
        (await call(robo, "project.create", { name: "Alone" })).visibility,
      ).toContain("Only the workspace owner sees");
      // Levels stay with people.
      for (const actor of [aide, robo])
        expect(
          await refused(set(call, actor, "Team", regular, "view")),
        ).toMatch(/^forbidden/);
      // With projects of its own it has Edit there, like any other.
      await call(w.boss, "access.limit", {
        agent: "robo",
        projects: [{ project: regular, level: "edit" }],
      });
      expect(await levels(call, robo)).toEqual({
        [regular]: "edit",
        mine: "edit",
      });
      expect(
        await refused(
          call(robo, "project.update", { slug: regular, name: "X" }),
        ),
      ).toContain("This needs the level Admin");
      expect(
        await refused(call(robo, "project.create", { name: "Another" })),
      ).toMatch(/^forbidden/);
    });
  });

  it("lets an Admin choose groups, but not open, orphan or outgrow a project", async () => {
    await inside(async (call, tx) => {
      const mine = (group: string, level: "none" | "view" | "edit" | "admin") =>
        refused(set(call, w.founder, group, regular, level));
      expect(await mine("Team", "view")).toBe("done");
      expect((await levels(call, w.tom))[regular]).toBe("view");
      expect(await mine("Team", "none")).toBe("done");
      expect(await levels(call, w.tom)).toEqual({});
      // Only the owner shows a hidden project to Everyone.
      for (const yes of [undefined, true])
        expect(
          await refused(set(call, w.founder, "Everyone", regular, "view", yes)),
        ).toBe(
          "forbidden: Only a workspace owner may make Project kolibriwort visible to everyone.",
        );
      await set(call, w.boss, "Everyone", regular, "view", true);
      expect(await mine("Everyone", "edit")).toBe("done");
      expect(await mine("Everyone", "none")).toBe("done");
      expect(await levels(call, w.tom)).toEqual({});
      // The last Admin group stays, and one without people does not count.
      const orphan = /without a group that has Admin/;
      expect(await mine("Founders", "edit")).toMatch(orphan);
      expect(await mine("Founders", "none")).toMatch(orphan);
      await call(w.boss, "group.create", { name: "Empty" });
      expect(await mine("Empty", "admin")).toBe("done");
      expect(await mine("Founders", "none")).toMatch(orphan);
      expect(await mine("Team", "admin")).toBe("done");
      expect(await mine("Founders", "edit")).toBe("done");
      expect(await mine("Founders", "admin")).toContain(
        "This needs the level Admin",
      );
      expect(
        await refused(set(call, w.tom, "Founders", regular, "admin")),
      ).toBe("done");
      // In a subproject the first setting replaces the parent's.
      await call(w.founder, "project.create", {
        name: "Inner",
        parent: regular,
      });
      expect(
        await refused(set(call, w.founder, "Team", "inner", "view")),
      ).toMatch(orphan);
      // Not through anything but the person, and not their agent.
      for (const more of [
        { via: "slack" as const },
        { proposed: true },
        { connectionId: w.agentA.id },
      ])
        expect(
          await refused(
            call(
              w.founder,
              "group.project",
              { group: "Team", project: regular, level: "view" },
              more,
            ),
          ),
        ).toContain("forbidden: Only a person");
      const shown = await call(w.founder, "access.explain", {
        project: regular,
      });
      expect(shown).toMatchObject({ everyone: "none", open: false });
      expect(shown.otherGroups).toEqual([]);
      // Groups themselves stay the owner's.
      for (const [name, input] of [
        ["group.create", { name: "Mine" }],
        ["group.member", { group: "Team", person: "fee", member: true }],
        ["group.list", {}],
      ] as [OpName, never][])
        expect(await refused(call(w.founder, name, input))).toMatch(
          /^forbidden: Only a workspace owner/,
        );
      void tx;
    });
  });

  it("lets a person who only views suggest, and keeps their cards", async () => {
    await inside(async (call, tx) => {
      const slug = "page-kolibriwort";
      const before = await call(w.founder, "doc.get", { slug });
      const asked = (await call(w.agentB, "request.ask", {
        activity: "Sorting",
        blocker: "A choice",
        question: "Which one?",
        options: ["One", "Two"],
        recommended: "One",
        reason: "Cheaper",
        fallback: "One",
        deadline: "2026-06-11T09:00:00Z",
        task: w.regular.values.number[0] as number,
      } as never)) as unknown as { id: string };
      await call(w.boss, "group.member", {
        group: "Team",
        person: "fee",
        member: true,
      });
      await set(call, w.boss, "Team", regular, "view");
      await set(call, w.boss, "Founders", regular, "none");
      // Tom and Fee read all of it now, and change nothing.
      expect(
        await refused(
          call(w.tom, "comment.add", {
            id: w.regular.values.number[0] as number,
            text: "Hello",
          }),
        ),
      ).toBe("forbidden: This needs the level Edit in its project.");
      const suggestion = await call(w.tom, "doc.update", {
        slug,
        title: "A better name",
        reason: "Clearer",
      });
      // Fee owns the page but can no longer change it: the owner decides.
      expect(suggestion).toMatchObject({ suggested: true, recipient: "boss" });
      expect((await call(w.tom, "doc.get", { slug })).title).toBe(before.title);
      expect(await refused(call(w.tom, "doc.archive", { slug }))).toMatch(
        /^forbidden: This needs the level Edit/,
      );
      const id = (suggestion as unknown as { suggestionId: string })
        .suggestionId;
      expect(await refused(call(w.tom, "suggestion.apply", { id }))).toMatch(
        /^forbidden/,
      );
      await call(w.boss, "suggestion.apply", { id });
      expect((await call(w.tom, "doc.get", { slug })).title).toBe(
        "A better name",
      );
      // The question asked before is still on Fee's list; the answer would
      // steer work in the project, so it takes Edit.
      expect(JSON.stringify(await call(w.founder, "inbox.list", {}))).toContain(
        asked.id,
      );
      expect(
        await refused(
          call(w.founder, "request.answer", {
            id: asked.id,
            reply: "One",
          }),
        ),
      ).toMatch(/^forbidden: This needs the level Edit/);
      void tx;
    });
  });

  it("keeps the settings of a project that moves or is taken away", async () => {
    await inside(async (call) => {
      const { id } = await call(w.boss, "project.create", { name: "Alpaka" });
      await set(call, w.boss, "Everyone", "alpaka", "edit", true);
      await call(w.boss, "project.delete", { slug: "alpaka" });
      const entry = (await call(w.boss, "history.list", { limit: 50 })).find(
        ({ op }) => op === "project.delete",
      );
      await call(w.boss, "history.revert", { id: entry?.id as string });
      expect((await levels(call, w.tom)).alpaka).toBe("edit");
      expect((await call(w.tom, "project.get", { slug: "alpaka" })).id).toBe(
        id,
      );
    });
  });
});
