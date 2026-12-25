import { sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { rightsChanged } from "../../src/acl/rights.ts";
import {
  type Actor,
  callOp,
  EventBus,
  type LiveEvent,
  mayHear,
  type OpContext,
  OpError,
  type OpInput,
  type OpName,
} from "../../src/index.ts";
import { waitForUpdate } from "../../src/ops/wait.ts";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

const management = "plan-quarzmond";
const regular = "plan-kolibriwort";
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
const slugs = async (tx: OpContext["db"], actor: Actor) =>
  (await caller(tx)(actor, "project.list", {})).map(({ slug }) => slug).sort();
const edit = (project: string) => ({ project, level: "edit" as const });

it("names an archived project in me as long as its tasks are listed", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const agent = await w.connect(
      w.founder,
      { name: "Archivist", projects: [edit(regular)] },
      tx,
    );
    const seen = async () => ({
      me: (await call(agent, "me", {})).projects,
      tasks: (await call(agent, "task.list", {})).map(({ id }) => id).sort(),
    });
    const before = await seen();
    expect(before.me).toEqual([edit(regular)]);
    expect(before.tasks.length).toBeGreaterThan(0);
    await call(w.boss, "project.archive", { slug: regular });
    expect(await seen()).toEqual(before);
  });
});

it("connects agents with projects of their own", async () => {
  await takenBack(async (tx) => {
    const a = await w.connect(
      w.founder,
      { name: "Alpha", projects: [edit(management)] },
      tx,
    );
    // Before the approval, not after it.
    expect(w.approvedWithOwn).toBe(true);
    const b = await w.connect(
      w.founder,
      { name: "Beta", projects: [{ project: regular, level: "view" }] },
      tx,
    );
    const same = await w.connect(w.founder, { name: "Gamma" }, tx);
    expect(w.approvedWithOwn).toBe(false);
    const none = await w.connect(
      w.founder,
      { name: "Delta", projects: [] },
      tx,
    );
    expect(await slugs(tx, a)).toEqual([management]);
    expect(await slugs(tx, b)).toEqual([regular]);
    expect(await slugs(tx, same)).toEqual([regular, management]);
    expect(await slugs(tx, none)).toEqual([]);
    const call = caller(tx);
    // It knows its projects, and what it may do there.
    expect((await call(a, "me", {})).projects).toEqual([edit(management)]);
    expect((await call(b, "me", {})).projects).toEqual([
      { project: regular, level: "view" },
    ]);
    expect((await call(none, "me", {})).projects).toEqual([]);
    expect(await call(same, "me", {})).not.toHaveProperty("projects");
    await call(a, "task.create", { title: "Mine", project: management });
    for (const [actor, project] of [
      [a, regular],
      [b, regular],
      [none, regular],
    ] as const)
      expect(
        await refusal(call(actor, "task.create", { title: "No", project })),
      ).toBeDefined();
    // Connecting it again without a choice keeps what it has.
    await w.connect(w.founder, { agent: "agent-a" }, tx);
    expect(await slugs(tx, w.agentA)).toEqual([management]);
  });
});

it("never gives an agent more than its person", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    // Tom cannot name what he cannot see, and learns nothing about it.
    const hidden = await refusal(
      w.connect(w.tom, { name: "Tim", projects: [edit(management)] }, tx),
    );
    const missing = await refusal(
      w.connect(w.tom, { name: "Tim", projects: [edit("plan-nowhere")] }, tx),
    );
    expect(hidden?.code).toBe("not_found");
    expect(hidden?.message).toBe(missing?.message);
    const agent = await w.connect(
      w.tom,
      { name: "Tim", projects: [edit(regular)] },
      tx,
    );
    const shown = await call(w.tom, "access.projects", { agent: agent.handle });
    expect(shown.chosen).toEqual([edit(regular)]);
    expect(JSON.stringify(shown)).not.toContain("quarzmond");
    // The set stays, but the person's own rights are the limit.
    await tx.execute(
      sql`update ours_group_project set level = 'view' where project_id = ${w.regular.project}`,
    );
    expect((await call(agent, "me", {})).projects).toEqual([
      { project: regular, level: "view" },
    ]);
    expect(
      (await call(w.tom, "access.projects", {})).projects.map(
        ({ slug, most }) => [slug, most],
      ),
    ).toEqual([[regular, "view"]]);
    await tx.execute(sql`delete from ours_group_member`);
    expect(await slugs(tx, agent)).toEqual([]);
  });
});

it("lets only its person and, to take away, the workspace owner choose", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    const limit = (
      actor: Actor,
      projects: OpInput<"access.limit">["projects"],
    ) => call(actor, "access.limit", { agent: "agent-b", projects });
    for (const actor of [w.tom, w.agentA, w.agentB]) {
      expect((await refusal(limit(actor, null)))?.code).toBe("forbidden");
      expect(
        (await refusal(call(actor, "access.projects", { agent: "agent-b" })))
          ?.code,
      ).toBe("forbidden");
    }
    for (const more of [
      { via: "slack" as const },
      { proposed: true },
      { connectionId: w.agentB.id },
    ])
      expect(
        (
          await refusal(
            caller(tx, more)(w.founder, "access.limit", {
              agent: "agent-b",
              projects: null,
            }),
          )
        )?.code,
      ).toBe("forbidden");
    // The workspace owner takes away, and gives nothing.
    for (const more of [
      null,
      [edit(management)],
      [edit(regular), edit(management)],
    ])
      expect((await refusal(limit(w.boss, more)))?.message).toContain(
        "only take projects away",
      );
    expect(await slugs(tx, w.agentB)).toEqual([regular]);
    const view = [{ project: regular, level: "view" as const }];
    await limit(w.boss, view);
    expect((await call(w.agentB, "me", {})).projects).toEqual(view);
    expect((await refusal(limit(w.boss, [edit(regular)])))?.code).toBe(
      "forbidden",
    );
    const shown = await call(w.boss, "access.projects", { agent: "agent-b" });
    expect(shown.person).toBe("Fee");
    expect(shown.projects.map(({ slug, most }) => [slug, most])).toEqual([
      [regular, "view"],
    ]);
    // Its person may give it everything back.
    await limit(w.founder, null);
    expect(await slugs(tx, w.agentB)).toEqual([regular, management]);
    // An agent that has what its person has can be narrowed by the owner too.
    await limit(w.boss, view);
    expect(await slugs(tx, w.agentB)).toEqual([regular]);
  });
});

it("covers subprojects, and follows a project that moves", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    await call(w.founder, "project.create", {
      slug: "inner",
      name: "Inner",
      parent: regular,
    });
    await call(w.founder, "access.limit", {
      agent: "agent-b",
      projects: [edit(regular), { project: "inner", level: "view" }],
    });
    expect((await call(w.agentB, "me", {})).projects).toEqual(
      expect.arrayContaining([
        edit(regular),
        { project: "inner", level: "view" },
      ]),
    );
    // Raising a subproject above what the agent has there is giving, too.
    expect(
      (
        await refusal(
          call(w.boss, "access.limit", {
            agent: "agent-b",
            projects: [edit("inner")],
          }),
        )
      )?.code,
    ).toBe("forbidden");
    await call(w.founder, "access.limit", {
      agent: "agent-b",
      projects: [edit(regular)],
    });
    expect(await slugs(tx, w.agentB)).toEqual(["inner", regular]);
    // Tom no longer sees it there, so this move is the owner's.
    await call(w.boss, "project.update", {
      slug: "inner",
      parent: management,
    });
    expect(await slugs(tx, w.agentB)).toEqual([regular]);
  });
});

it("lists a subproject that stays when the person loses its parent", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    // Rights set by hand, as they are after the owner changed the groups.
    const project = async (slug: string, parent: string) => {
      await tx.execute(
        sql`insert into project (slug, name, tier, parent_id) select ${slug}, ${slug}, 'produkt', id from project where slug = ${parent}`,
      );
    };
    await project("inner", management);
    await project("deep", "inner");
    await call(w.founder, "access.limit", {
      agent: "agent-a",
      projects: [edit(management)],
    });
    await tx.execute(
      sql`insert into ours_group_project select g.id, p.id, 'edit' from ours_group g, project p where g.name = 'Founders' and p.slug = 'inner'`,
    );
    await tx.execute(
      sql`delete from ours_group_project where project_id = ${w.management.project}`,
    );
    await tx.execute(
      sql`insert into ours_group_project select g.id, ${w.management.project}, 'edit' from ours_group g where g.name = 'Team'`,
    );
    await tx.execute(sql`select set_config('zack.rights', '', true)`);
    expect(await slugs(tx, w.agentA)).toEqual(["deep", "inner"]);
    const shown = await call(w.founder, "access.projects", {
      agent: "agent-a",
    });
    expect(shown.chosen).toEqual([edit("inner")]);
    expect(JSON.stringify(shown)).not.toContain(management);
    // Saving what is shown keeps what the agent has.
    await call(w.founder, "access.limit", {
      agent: "agent-a",
      projects: shown.chosen,
    });
    expect(await slugs(tx, w.agentA)).toEqual(["deep", "inner"]);
  });
});

it("gives an agent no way to more", async () => {
  await takenBack(async (tx) => {
    const calls: [OpName, Record<string, unknown>][] = [
      ["access.limit", { agent: "agent-b", projects: null }],
      ["access.projects", {}],
      ["connection.request", { code: "WXYZ-EFGH" }],
      ["connection.decide", { code: "WXYZ-EFGH", decision: "approve" }],
      ["connection.pair", {}],
      ["token.create", { name: "More" }],
      ["token.create", { name: "More", actor: "agent-a" }],
      ["agent.create", { handle: "helper" }],
      ["agent.autonomy", { preset: "self" }],
      ["group.member", { group: "Founders", person: "tom", member: true }],
      ["history.revert", { id: crypto.randomUUID() }],
      ["client.create", { name: "Acme" }],
    ];
    const [{ id: connectionId }] = (
      (await tx.execute(
        sql`select id from agent_connection where agent_id = ${w.agentB.id} and revoked_at is null`,
      )) as unknown as { rows: { id: string }[] }
    ).rows;
    calls.push(["connection.update", { id: connectionId, access: "admin" }]);
    for (const more of [{}, { connectionId, app: true, via: "ui" as const }])
      for (const [name, input] of calls)
        expect(
          (await refusal(caller(tx, more)(w.agentB, name, input as never)))
            ?.code,
          name,
        ).toMatch(/forbidden|validation/);
    // What it says about itself still works.
    await caller(tx, { connectionId })(w.agentB, "connection.update", {
      id: connectionId,
      capabilities: ["Shell"],
    });
  });
});

it("ends the agent's streams and waits when a project goes", async () => {
  const bus = new EventBus();
  const events: LiveEvent[] = [];
  bus.subscribe((event) => events.push(event));
  const set = (projects: OpInput<"access.limit">["projects"]) =>
    callOp({ ...w.ctx(w.founder), bus }, "access.limit", {
      agent: "agent-b",
      projects,
    });
  let reads = 0;
  const waiting = waitForUpdate(
    { ...w.ctx(w.agentB), bus } as never,
    30,
    () => false,
    async () => ++reads,
    () => 30_000,
  );
  await new Promise((resolve) => setTimeout(resolve, 50));
  await set([]);
  await waiting;
  const concerns = (actor: Actor) =>
    events.some((event) => rightsChanged(event, actor));
  expect(concerns(w.agentB)).toBe(true);
  // Nobody else has to load everything again.
  for (const actor of [w.founder, w.agentA, w.tom, w.boss])
    expect(concerns(actor)).toBe(false);
  // Its next answer is already without the project.
  expect(await slugs(w.database.db, w.agentB)).toEqual([]);
  events.length = 0;
  await set([edit(regular)]);
  expect(concerns(w.agentB)).toBe(true);
  // A person's loss reaches their agents as well.
  expect(
    rightsChanged(
      {
        entity: "access",
        id: "",
        op: "",
        actorId: null,
        audience: [w.founder.id],
      },
      w.agentB,
    ),
  ).toBe(true);
});

it("keeps changes of rights out of what agents hear and read", async () => {
  const [task] = await w.query<{ id: string }>(
    `select id from task where project_id = '${w.management.project}'`,
  );
  const audience = [w.founder.id];
  // The person hears it; the agent's project is another one.
  const event = { ...task, op: "request.answer", audience };
  expect(await mayHear(w.ctx(w.founder), event)).toBe(true);
  expect(await mayHear(w.ctx(w.agentA), event)).toBe(true);
  expect(await mayHear(w.ctx(w.agentB), event)).toBe(false);
  const rights = { id: w.regular.project, op: "access.limit", audience };
  expect(await mayHear(w.ctx(w.founder), rights)).toBe(true);
  expect(await mayHear(w.ctx(w.agentB), rights)).toBe(false);
  await takenBack(async (tx) => {
    const call = caller(tx);
    await call(w.founder, "access.limit", {
      agent: "agent-b",
      projects: [{ project: regular, level: "view" }],
    });
    const entries = async (actor: Actor) =>
      (await call(actor, "history.list", { limit: 50 })).filter(({ op }) =>
        op.startsWith("access."),
      );
    const [entry] = await entries(w.founder);
    expect(entry).toMatchObject({ entity: "actor", undoable: false });
    expect((await entries(w.boss)).length).toBeGreaterThan(0);
    for (const actor of [w.tom, w.agentA, w.agentB])
      expect(await entries(actor)).toEqual([]);
    expect(
      (await refusal(call(w.founder, "history.revert", { id: entry.id })))
        ?.code,
    ).toBe("validation");
  });
});

it("changes nothing while the rules are switched off", async () => {
  vi.stubEnv("ZACK_ACL", "off");
  try {
    const error = await refusal(
      callOp(w.ctx(w.founder), "access.limit", {
        agent: "agent-b",
        projects: [],
      }),
    );
    expect(error?.code).toBe("conflict");
    expect(
      (await callOp(w.ctx(w.founder), "access.projects", {})).enforced,
    ).toBe(false);
  } finally {
    vi.unstubAllEnvs();
  }
});

it("lets a member move a project in and out of an agent's projects", async () => {
  await takenBack(async (tx) => {
    const call = caller(tx);
    for (const slug of ["plan-top", "plan-low"]) {
      await call(w.boss, "project.create", { slug, name: slug });
      for (const group of ["Founders", "Team"])
        await call(w.boss, "group.project", {
          group,
          project: slug,
          level: "admin",
        });
    }
    const agent = await w.connect(
      w.founder,
      { name: "Alpha", projects: [edit("plan-top")] },
      tx,
    );
    // The same people see both, so no person's view changes: not the owner's matter.
    await call(w.tom, "project.update", {
      slug: "plan-low",
      parent: "plan-top",
    });
    expect(await slugs(tx, agent)).toEqual(["plan-low", "plan-top"]);
    await call(w.tom, "project.update", { slug: "plan-low", parent: null });
    expect(await slugs(tx, agent)).toEqual(["plan-top"]);
  });
});
