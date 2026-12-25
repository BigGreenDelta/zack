import {
  type Actor,
  callOp,
  EventBus,
  type OpContext,
  schema,
} from "@zack/core";
import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import * as w from "../../../../packages/core/test/hidden-projects/world";
import { createCrmHandler } from "./crm.server";
import { upload } from "./http.server";
import { createRelayHandler } from "./relay.server";
import { openTaskModal } from "./slack/actions";
import type { SlackConfig } from "./slack/config";
import { type FakeSlack, startFakeSlack } from "./slack/fake-slack";
import { runNotify, runUnfurl, scanNotifications } from "./slack/notify";
import { slackTask } from "./slack/task";

/**
 * The routes that are not operations - chat, customers, uploads, Slack - for
 * someone who may not see a project, and for an agent with its own projects.
 */
const state = vi.hoisted(() => ({ runtime: null as unknown }));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

const hidden = "quarzmond";
const management = `plan-${hidden}`;
const regular = "plan-kolibriwort";
const origin = "https://zack.example.test";
const bus = new EventBus();
const tokens: Record<string, string> = {};
const runtime = () => ({ db: w.database.db, bus });
const relay = createRelayHandler(async () => runtime());
const crm = createCrmHandler(async () => runtime());
const as = (actor: Actor): OpContext => ({
  ...w.ctx(actor),
  now: new Date(),
});
const users = {
  UBOSS: { name: "Bo", email: "bo@example.test" },
  UFEE: { name: "Fee", email: "fee@example.test" },
  UTOM: { name: "Tom", email: "tom@example.test" },
};
let slack: FakeSlack;
let config: SlackConfig;

beforeAll(async () => {
  await w.createWorld();
  state.runtime = runtime();
  vi.stubEnv("BETTER_AUTH_URL", origin);
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret");
  const people = { UBOSS: w.boss, UFEE: w.founder, UTOM: w.tom };
  for (const [id, user] of Object.entries(users)) {
    await w.database.db
      .insert(schema.user)
      .values({ id, ...user, emailVerified: true });
    await w.database.db
      .update(schema.actor)
      .set({ userId: id })
      .where(eq(schema.actor.id, people[id as keyof typeof people].id));
  }
  for (const [actor, owner] of [
    [w.boss, w.boss],
    [w.founder, w.founder],
    [w.tom, w.tom],
    [w.agentA, w.founder],
    [w.agentB, w.founder],
  ])
    tokens[actor.handle] = (
      await callOp(as(owner), "token.create", {
        name: `Test ${actor.handle}`,
        actor: actor.handle,
      })
    ).token;
  const token = "xoxb-test";
  slack = await startFakeSlack({ token, team: "T1", users });
  config = {
    token,
    signingSecret: "test",
    teamId: "T1",
    appId: undefined,
    appUrl: origin,
    baseUrl: slack.url,
  };
}, 300_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await slack?.close();
  await w.database?.close();
});

async function call(
  handler: typeof relay,
  area: "relay" | "crm",
  who: Actor,
  path: string,
  body?: unknown,
) {
  const response = await handler(
    new Request(`${origin}/api/v1/${area}/${path}`, {
      method: body === undefined ? "GET" : "POST",
      headers: {
        authorization: `Bearer ${tokens[who.handle]}`,
        ...(body === undefined ? {} : { "content-type": "application/json" }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    }),
    path.split("?")[0],
  );
  return { status: response.status, text: await response.text() };
}
const chat = (who: Actor, path: string, body?: unknown) =>
  call(relay, "relay", who, path, body);
const customers = (who: Actor, path: string, body?: unknown) =>
  call(crm, "crm", who, path, body);

/** What an open chat stream sends within a moment. */
async function stream(who: Actor, during: () => Promise<unknown>) {
  const controller = new AbortController();
  const response = await relay(
    new Request(`${origin}/api/v1/relay/stream`, {
      headers: { authorization: `Bearer ${tokens[who.handle]}` },
      signal: controller.signal,
    }),
    "stream",
  );
  expect(response.status).toBe(200);
  const reader = response.body?.getReader();
  let text = "";
  const pump = (async () => {
    const decoder = new TextDecoder();
    for (;;) {
      const part = await reader?.read().catch(() => undefined);
      if (!part || part.done) return;
      text += decoder.decode(part.value, { stream: true });
    }
  })();
  await vi.waitFor(() => expect(text).toContain("ready"));
  await during();
  await vi.waitFor(() => expect(text).toContain("the last word"), 5000);
  controller.abort();
  await pump;
  return text;
}

it("keeps the chat of a hidden project and its tasks to its readers", async () => {
  const task = w.management.values.number[0] as number;
  const secret = [`project:${management}`, `task:${task}`];
  for (const channel of secret)
    expect(
      (
        await chat(w.founder, "send", {
          channel,
          body: `Secret ${hidden} for @tom`,
        })
      ).status,
    ).toBe(201);
  await chat(w.founder, "send", {
    channel: `project:${regular}`,
    body: "Open to the team, @tom",
  });
  for (const who of [w.tom, w.agentB]) {
    const list = await chat(who, "channels");
    expect(list.status).toBe(200);
    expect(list.text).toContain(regular);
    expect(list.text).not.toContain(hidden);
    expect(list.text).not.toContain(`"task:${task}"`);
    const unread = await chat(who, "unread");
    expect(unread.status).toBe(200);
    expect(unread.text).not.toContain(hidden);
    // A hidden chat answers like one of something that does not exist.
    for (const [channel, missing] of [
      [secret[0], "project:plan-nowhere"],
      [secret[1], "task:99999"],
    ]) {
      const same = (text: string) =>
        text
          .replaceAll(/plan-nowhere|plan-quarzmond/g, "x")
          .replaceAll(/99999/g, String(task));
      for (const ask of [
        (name: string) => chat(who, `messages?channel=${name}`),
        (name: string) => chat(who, "messages", { channel: name }),
        (name: string) => chat(who, "send", { channel: name, body: "Hello?" }),
        (name: string) => chat(who, `stream?channel=${name}`),
      ]) {
        const no = await ask(channel);
        const free = await ask(missing);
        expect(no.status, channel).toBeGreaterThanOrEqual(400);
        expect(no.status).toBe(free.status);
        expect(same(no.text)).toBe(same(free.text));
      }
    }
    expect(
      (await chat(who, `messages?channel=project:${regular}`)).text,
    ).toContain("Open to the team");
  }
  expect(
    (await chat(w.agentA, `messages?channel=${secret[0]}`)).text,
  ).toContain(hidden);
  expect(
    (await chat(w.agentA, `messages?channel=project:${regular}`)).status,
  ).toBeGreaterThanOrEqual(400);
});

it("streams no message of a hidden project", async () => {
  const send = async () => {
    await chat(w.founder, "send", {
      channel: `project:${management}`,
      body: `Live ${hidden}`,
    });
    await chat(w.founder, "send", {
      channel: "room:team",
      body: "the last word",
    });
  };
  const [tom, agent, boss] = [
    await stream(w.tom, send),
    await stream(w.agentB, send),
    await stream(w.boss, send),
  ];
  expect(tom).not.toContain(hidden);
  expect(agent).not.toContain(hidden);
  expect(boss).toContain(`Live ${hidden}`);
});

it("answers customer pages with the caller's own projects", async () => {
  const add = (who: Actor, project: string, name: string) =>
    customers(who, "contacts", { project, name });
  const made = await add(w.agentA, management, `Client ${hidden}`);
  expect(made.status).toBe(201);
  const { id } = JSON.parse(made.text).data as { id: string };
  expect((await add(w.agentB, regular, "Client in sight")).status).toBe(201);
  expect((await add(w.agentA, regular, "No")).status).toBe(404);
  for (const who of [w.tom, w.agentB]) {
    const list = await customers(who, "contacts");
    expect(list.text).toContain("Client in sight");
    expect(list.text).not.toContain(hidden);
    const missing = await customers(who, `contact?id=${crypto.randomUUID()}`);
    expect(await customers(who, `contact?id=${id}`)).toEqual(missing);
    expect(
      (await customers(who, "contact-update", { id, name: "Mine" })).status,
    ).toBe(404);
    expect((await add(who, management, "No")).status).toBe(404);
  }
  expect((await customers(w.boss, `contact?id=${id}`)).text).toContain(hidden);
});

it("takes an upload only from an agent that may change something", async () => {
  const send = async () => {
    const form = new FormData();
    form.set("file", new File(["a"], "a.txt", { type: "text/plain" }));
    return (
      await upload(
        new Request(`${origin}/api/v1/files`, {
          method: "POST",
          headers: { authorization: `Bearer ${tokens[w.agentB.handle]}` },
          body: form,
        }),
      )
    ).status;
  };
  const level = (to: string) =>
    w.database.db.execute(
      sql`update ours_agent_project set level = ${to} where agent_id = ${w.agentB.id}`,
    );
  expect(await send()).toBe(201);
  await level("view");
  expect(await send()).toBe(403);
  await level("edit");
});

it("tells nobody in Slack about a project they do not see", async () => {
  await w.database.db.execute(sql`delete from slack_job`);
  const assigned = async (project: string, title: string) =>
    callOp(as(w.boss), "task.create", { title, project, assignee: "fee" });
  // Both go to Fee, and to Tom, who is put on them behind the rules' back.
  const secret = await assigned(management, `Count ${hidden}`);
  const open = await assigned(regular, "Count the open crates");
  // Cards about a page name it, and a report carries its text.
  await w.database.db.execute(
    sql`insert into inbox_item (actor_id, kind, action, title, meta)
      select ${w.tom.id}, kind, action, title, meta from inbox_item
      where meta->>'kind' in ('doc_report', 'doc_suggestions') and cleared_at is null`,
  );
  for (const { num } of [secret, open])
    await w.database.db.execute(
      sql`update inbox_item set actor_id = ${w.tom.id} where task_id = (select id from task where num = ${num})`,
    );
  await scanNotifications(runtime());
  const jobs = await w.database.db.select().from(schema.slackJob);
  for (const job of jobs)
    if (job.payload?.kind === "notify")
      await runNotify(runtime(), config, job, job.payload);
  const told = JSON.stringify(slack.replies("UTOM"));
  expect(told).toContain("Count the open crates");
  expect(told).toContain("The price is missing kolibriwort");
  expect(told).not.toContain(hidden);
});

it("previews a link in a channel only if everyone may read it", async () => {
  const loose = await callOp(as(w.boss), "task.create", { title: "Lunch" });
  const link = (num: unknown) => `${origin}/?t=${num}`;
  await runUnfurl(runtime(), config, {
    team: "T1",
    user: "UFEE",
    channel: "C1",
    ts: "1.1",
    links: [
      link(w.management.values.number[0]),
      `${origin}/wiki/page-${hidden}`,
      link(loose.num),
      `${origin}/wiki/handbook`,
    ],
  });
  const sent = JSON.stringify(slack.called("chat.unfurl"));
  expect(sent).toContain("Lunch");
  expect(sent).toContain("Handbook");
  expect(sent).not.toContain(hidden);
});

it("makes no task from Slack in a project out of sight", async () => {
  const make = async (project: string) => {
    const [job] = await w.database.db
      .insert(schema.slackJob)
      .values({ id: `hidden:${project}`, payload: { kind: "test" } } as never)
      .returning();
    return slackTask(
      runtime() as never,
      job as never,
      w.tom,
      { title: "From Slack", project },
      "https://slack.example.test/1",
    ).then(
      () => "made",
      (error: Error) => error.message.replaceAll(project, "x"),
    );
  };
  expect(await make(regular)).toBe("made");
  const refused = await make(management);
  expect(refused).not.toBe("made");
  expect(refused).toBe(await make("plan-nowhere"));
});

it("offers only one's own projects in the Slack form", async () => {
  const offered = async (actor: Actor) => {
    await openTaskModal(runtime(), config, {
      triggerId: "t",
      text: "Do this",
      actor,
      language: "en",
    });
    return JSON.stringify(slack.called("views.open").at(-1)?.args.view);
  };
  expect(await offered(w.tom)).toContain(regular);
  expect(await offered(w.tom)).not.toContain(hidden);
  expect(await offered(w.founder)).toContain(management);
});
