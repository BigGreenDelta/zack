import { sql } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { rightsChanged } from "../../src/acl/rights.ts";
import {
  type Actor,
  callOp,
  EventBus,
  type LiveEvent,
  type OpContext,
  OpError,
  type OpInput,
  type OpName,
  schema as s,
} from "../../src/index.ts";
import { waitForUpdate } from "../../src/ops/wait.ts";
import * as w from "./world.ts";

// The owner sets rights with the full role, which this mode takes away.
describe.skipIf(process.env.ZACK_ACL === "always")("groups", () => {
  beforeAll(() => w.createWorld(), 300_000);
  afterAll(() => w.database.close());

  const undo = new Error("take back");
  const takenBack = (run: (tx: OpContext["db"]) => Promise<void>) =>
    w.database.db
      .transaction(async (tx) => {
        await run(tx);
        throw undo;
      })
      .catch((error) => {
        if (error !== undo) throw error;
      });
  const management = "plan-quarzmond";
  const regular = "plan-kolibriwort";
  /** Calls in a transaction; a refusal takes back only itself. */
  const caller =
    (tx: OpContext["db"], more: Partial<OpContext> = {}) =>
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
  const sees = async (tx: OpContext["db"], actor: Actor, slug: string) =>
    (await caller(tx)(actor, "project.list", {})).some(
      (project) => project.slug === slug,
    );

  const share = (
    tx: OpContext["db"],
    project: string,
    level: "none" | "view" | "edit",
    bus?: EventBus,
  ) =>
    caller(tx, { bus })(w.boss, "group.project", {
      group: "Everyone",
      project,
      level,
      openToEveryone: true,
    });

  it("lets only the workspace owner in person see or change rights", async () => {
    const [agent] = await w.database.db
      .insert(s.actor)
      .values({
        kind: "agent",
        handle: "boss-agent",
        name: "Boss agent",
        ownerId: w.boss.id,
      })
      .returning();
    const calls: [OpName, Record<string, unknown>][] = [
      ["group.list", {}],
      ["access.explain", { project: management }],
      ["group.create", { name: "Mine" }],
      ["group.rename", { group: "Team", name: "Mine" }],
      ["group.delete", { group: "Team", openToEveryone: true }],
      ["group.member", { group: "Founders", person: "tom", member: true }],
      ["group.project", { group: "Team", project: regular, level: "view" }],
    ];
    for (const [name, input] of calls) {
      for (const ctx of [
        // Fee has Admin in both projects, which lets her do these two.
        ...(name === "access.explain" || name === "group.project"
          ? []
          : [w.ctx(w.founder)]),
        w.ctx(w.tom),
        w.ctx(w.agentA),
        w.ctx(agent),
        { ...w.ctx(w.boss), via: "slack" as const },
        { ...w.ctx(w.boss), proposed: true },
        { ...w.ctx(w.boss), connectionId: agent.id },
      ]) {
        const error = await refusal(callOp(ctx, name, input as never));
        expect(error?.code, `${name} as ${ctx.actor.handle}`).toBe(
          name === "access.explain" && ctx.actor === w.tom
            ? "not_found"
            : "forbidden",
        );
        expect(error?.message).not.toContain(w.management.word);
      }
    }
  });

  it("keeps a subproject closed when its only group is deleted", async () => {
    await takenBack(async (tx) => {
      const call = caller(tx);
      // Subprojects that only their own group keeps from the parent's groups
      // and from Everyone; one has a second group, one is deleted meanwhile.
      await share(tx, regular, "view");
      await call(w.boss, "project.create", {
        slug: "inner",
        name: "Inner",
        parent: regular,
      });
      await call(w.boss, "group.project", {
        group: "Founders",
        project: "inner",
        level: "edit",
      });
      for (const slug of ["second", "shared", "gone"]) {
        await call(w.boss, "project.create", {
          slug,
          name: slug,
          parent: regular,
        });
        await call(w.boss, "group.project", {
          group: "Founders",
          project: slug,
          level: "view",
        });
      }
      await call(w.boss, "group.project", {
        group: "Team",
        project: "shared",
        level: "view",
      });
      // Everyone has None here beside the group: closed all the same.
      await call(w.boss, "project.create", {
        slug: "beside",
        name: "beside",
        parent: regular,
      });
      await tx.execute(
        sql`insert into ours_group_project select g.id, p.id, case g.name when 'Founders' then 'view' else 'none' end
          from ours_group g, project p where g.name in ('Founders', 'Everyone') and p.slug = 'beside'`,
      );
      await call(w.boss, "project.delete", { slug: "gone" });
      const deletion = (
        await call(w.boss, "history.list", { limit: 200 })
      ).find(({ op }) => op === "project.delete");
      expect(await sees(tx, w.tom, "inner")).toBe(false);
      const deleted = await call(w.boss, "group.delete", {
        group: "Founders",
      });
      expect(deleted.closed).toEqual([
        { slug: "inner", name: "Inner" },
        { slug: "beside", name: "beside" },
        { slug: "second", name: "second" },
      ]);
      await call(w.boss, "history.revert", { id: deletion?.id as string });
      for (const slug of ["inner", "second", "gone"])
        for (const actor of [w.tom, w.founder])
          expect(await sees(tx, actor, slug), slug).toBe(false);
      expect(await sees(tx, w.tom, "shared")).toBe(true);
      expect(await sees(tx, w.tom, management)).toBe(false);
      expect(await sees(tx, w.founder, management)).toBe(false);
      expect(
        (await call(w.boss, "group.list", {})).groups.map(({ name }) => name),
      ).toEqual(["Everyone", "Team"]);
    });
  });

  it("hides a project whose last group goes, and asks before Everyone gets it", async () => {
    await takenBack(async (tx) => {
      const call = caller(tx);
      const off = (group: string, project: string) =>
        call(w.boss, "group.project", { group, project, level: "none" });
      await off("Founders", regular);
      expect(await sees(tx, w.founder, regular)).toBe(false);
      await off("Team", regular);
      expect(await sees(tx, w.tom, regular)).toBe(false);
      const everyone = {
        group: "Everyone",
        project: regular,
        level: "view",
      } as const;
      expect(
        (await refusal(call(w.boss, "group.project", everyone)))?.code,
      ).toBe("conflict");
      expect(await sees(tx, w.tom, regular)).toBe(false);
      await share(tx, regular, "view");
      expect(await sees(tx, w.founder, regular)).toBe(true);
      // A subproject whose own groups go does not fall back to its parent's.
      await call(w.boss, "project.create", {
        slug: "inner",
        name: "Inner",
        parent: management,
      });
      await call(w.boss, "group.project", {
        group: "Team",
        project: "inner",
        level: "view",
      });
      expect(await sees(tx, w.tom, "inner")).toBe(true);
      expect(await sees(tx, w.founder, "inner")).toBe(false);
      await off("Team", "inner");
      expect(await sees(tx, w.tom, "inner")).toBe(false);
      expect(await sees(tx, w.founder, "inner")).toBe(false);
    });
  });

  it("asks before a move or a deletion opens a project", async () => {
    await takenBack(async (tx) => {
      const call = caller(tx);
      for (const [slug, parent] of [
        ["inner", management],
        ["open-one", undefined],
      ] as const)
        await call(w.boss, "project.create", { slug, name: slug, parent });
      await share(tx, "open-one", "view");
      await call(w.boss, "group.project", {
        group: "Founders",
        project: "open-one",
        level: "admin",
      });
      const out = { slug: "inner", parent: "open-one" };
      // Who may edit it, but is not the owner, cannot open it at all.
      for (const openToEveryone of [undefined, true])
        expect(
          (
            await refusal(
              call(w.founder, "project.update", { ...out, openToEveryone }),
            )
          )?.code,
        ).toBe("forbidden");
      const error = await refusal(call(w.boss, "project.update", out));
      expect(error?.code).toBe("conflict");
      expect(error?.message).toContain("inner");
      // An ordinary change, and a move inside closed projects, ask nothing.
      await call(w.founder, "project.update", { slug: "inner", name: "Core" });
      await tx.execute(
        sql`update agent_run set state = 'succeeded', ended_at = now() where state = 'running'`,
      );
      const removal = {
        slug: management,
        content: "move" as const,
        target: "open-one",
      };
      const moved = await refusal(call(w.boss, "project.delete", removal));
      expect(moved?.message).toContain("Core");
      expect(moved?.message).toContain("Project quarzmond");
      await call(w.boss, "project.update", { ...out, openToEveryone: true });
      expect(await sees(tx, w.tom, "inner")).toBe(true);
      expect(await sees(tx, w.tom, management)).toBe(false);
      // Without subprojects the content alone would open.
      expect(
        (await refusal(call(w.boss, "project.delete", removal)))?.message,
      ).toContain("Project quarzmond");
    });
  });

  it("asks before undoing a move opens a project", async () => {
    await takenBack(async (tx) => {
      const call = caller(tx);
      await call(w.boss, "project.create", { slug: "hall", name: "Hall" });
      await share(tx, "hall", "view");
      await call(w.boss, "project.create", {
        slug: "loose",
        name: "Loose",
        parent: "hall",
      });
      expect(await sees(tx, w.tom, "loose")).toBe(true);
      await call(w.boss, "project.update", {
        slug: "loose",
        parent: management,
      });
      expect(await sees(tx, w.tom, "loose")).toBe(false);
      const entry = (await call(w.boss, "history.list", { limit: 200 })).find(
        ({ op, before }) =>
          op === "project.update" &&
          (before as { slug?: string }).slug === "loose",
      );
      if (!entry) throw new Error("No history entry.");
      expect(
        (await refusal(call(w.boss, "history.revert", { id: entry.id })))?.code,
      ).toBe("conflict");
      await call(w.boss, "history.revert", {
        id: entry.id,
        openToEveryone: true,
      });
      expect(await sees(tx, w.tom, "loose")).toBe(true);
    });
  });

  it("writes every change into the history, for the owner only", async () => {
    await takenBack(async (tx) => {
      const call = caller(tx);
      await call(w.boss, "group.create", { name: "Guests" });
      await call(w.boss, "group.rename", { group: "Guests", name: "Visitors" });
      const visitors = { group: "Visitors" };
      await call(w.boss, "group.member", {
        ...visitors,
        person: "tom",
        member: true,
      });
      await call(w.boss, "group.project", {
        ...visitors,
        project: management,
        level: "view",
      });
      await call(w.boss, "group.delete", visitors);
      const entries = (
        await call(w.boss, "history.list", { limit: 200 })
      ).filter(({ before, after }) =>
        /Guests|Visitors/.test(JSON.stringify([before, after])),
      );
      expect(entries.map(({ op }) => op).sort()).toEqual([
        "group.create",
        "group.delete",
        "group.member",
        "group.project",
        "group.rename",
      ]);
      expect(entries.find(({ op }) => op === "group.project")).toMatchObject({
        before: { group: "Visitors", level: "none" },
        after: { group: "Visitors", level: "view" },
      });
      for (const actor of [w.founder, w.tom, w.agentA]) {
        const list = await call(actor, "history.list", { limit: 200 });
        expect(list.filter(({ op }) => op.startsWith("group."))).toEqual([]);
      }
      const [entry] = (
        await call(w.boss, "history.list", { limit: 200 })
      ).filter(({ op }) => op === "group.delete");
      expect(entry.undoable).toBe(false);
      expect(
        (await refusal(call(w.boss, "history.revert", { id: entry.id })))?.code,
      ).toBe("validation");
    });
  });

  it("tells exactly the people whose rights changed", async () => {
    await takenBack(async (tx) => {
      const bus = new EventBus();
      const seen: LiveEvent[] = [];
      bus.subscribe((event) => seen.push(event));
      const call = caller(tx, { bus });
      const told = async (run: () => Promise<unknown>) => {
        seen.length = 0;
        await run();
        return [w.boss, w.founder, w.tom, w.agentA]
          .filter((actor) => seen.some((event) => rightsChanged(event, actor)))
          .map(({ handle }) => handle);
      };
      const team = (level: "none" | "view") => () =>
        call(w.boss, "group.project", {
          group: "Team",
          project: management,
          level,
        });
      expect(await told(team("view"))).toEqual(["tom"]);
      expect(await told(team("view"))).toEqual([]);
      expect(await told(team("none"))).toEqual(["tom"]);
      expect(
        await told(() =>
          call(w.boss, "group.member", {
            group: "Founders",
            person: "fee",
            member: false,
          }),
        ),
      ).toEqual(["fee", "agent-a"]);
      expect(
        await told(() =>
          call(w.boss, "project.create", { slug: "new", name: "New" }),
        ),
      ).toEqual([]);
      expect(
        await told(() =>
          call(w.boss, "project.update", { slug: "new", parent: regular }),
        ),
      ).toEqual(["tom"]);
      // Everyone is told, and an agent whose own project it is.
      expect(await told(() => share(tx, management, "edit", bus))).toEqual([
        "fee",
        "tom",
        "agent-a",
      ]);
    });
  });

  it("ends an open wait when the reader's rights change", async () => {
    const bus = new EventBus();
    let reads = 0;
    const started = Date.now();
    const wait = waitForUpdate(
      { ...w.ctx(w.tom), bus } as never,
      10,
      () => false,
      async () => {
        reads++;
        return "old";
      },
      () => Number.POSITIVE_INFINITY,
    );
    await callOp({ ...w.ctx(w.boss), bus }, "group.member", {
      group: "Founders",
      person: "tom",
      member: true,
    });
    expect(await wait).toBe("old");
    expect(reads).toBe(1);
    expect(Date.now() - started).toBeLessThan(2000);
    await callOp(w.ctx(w.boss), "group.member", {
      group: "Founders",
      person: "tom",
      member: false,
    });
  });

  it("explains who sees a project and why", async () => {
    await takenBack(async (tx) => {
      const call = caller(tx);
      const explain = async (project: string) => {
        const { people, ...rest } = await call(w.boss, "access.explain", {
          project,
        });
        return {
          ...rest,
          people: Object.fromEntries(
            people.map((x) => [x.handle, [x.level, x.why, ...x.groups]]),
          ),
        };
      };
      await call(w.boss, "project.create", {
        slug: "inner",
        name: "Inner",
        parent: management,
      });
      expect(await explain("inner")).toEqual({
        project: "inner",
        open: false,
        everyone: "none",
        closedBy: { slug: management, name: "Project quarzmond" },
        groups: [{ name: "Founders", level: "admin" }],
        otherGroups: ["Team"],
        people: {
          boss: ["admin", "owner"],
          fee: ["admin", "groups", "Founders"],
          tom: ["none", "groups"],
          "agent-a": ["edit", "own projects"],
          "agent-b": ["none", "own projects"],
        },
      });
      await call(w.boss, "project.create", { slug: "free", name: "Free" });
      expect(await explain("free")).toMatchObject({
        open: false,
        closedBy: null,
        groups: [],
        people: { tom: ["none", "groups"] },
      });
      await share(tx, "free", "edit");
      expect(await explain("free")).toMatchObject({
        open: true,
        everyone: "edit",
        closedBy: { slug: "free" },
        groups: [],
        people: { tom: ["edit", "open"], "agent-a": ["none", "own projects"] },
      });
    });
  });

  it("refuses names that are taken, agents as members and unknown groups", async () => {
    await takenBack(async (tx) => {
      const call = caller(tx);
      const code = async (promise: Promise<unknown>) =>
        (await refusal(promise))?.code;
      expect(await code(call(w.boss, "group.create", { name: "team" }))).toBe(
        "conflict",
      );
      expect(
        await code(
          call(w.boss, "group.rename", { group: "Team", name: "Founders" }),
        ),
      ).toBe("conflict");
      expect(
        await code(
          call(w.boss, "group.member", {
            group: "Team",
            person: "agent-a",
            member: true,
          }),
        ),
      ).toBe("validation");
      expect(await code(call(w.boss, "group.delete", { group: "No" }))).toBe(
        "not_found",
      );
    });
  });

  it("changes no rights while the rules are switched off", async () => {
    vi.stubEnv("ZACK_ACL", "off");
    try {
      const error = await refusal(
        callOp(w.ctx(w.boss), "group.create", { name: "Late" }),
      );
      expect(error?.code).toBe("conflict");
      expect((await callOp(w.ctx(w.boss), "group.list", {})).enforced).toBe(
        false,
      );
    } finally {
      vi.unstubAllEnvs();
    }
  });

  it("keeps nothing back after a refused or ordinary write", async () => {
    await takenBack(async (tx) => {
      const call = caller(tx);
      await call(w.boss, "group.create", { name: "Guests" });
      await call(w.boss, "group.member", {
        group: "Guests",
        person: "tom",
        member: true,
      });
      const [row] = (
        (await tx.execute(
          sql`select current_setting('zack.rights', true) as kept`,
        )) as unknown as { rows: { kept: string | null }[] }
      ).rows;
      expect(row.kept || "").toBe("");
    });
  });
});
