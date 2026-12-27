import { createHmac } from "node:crypto";
import { callOp, schema } from "@zack/core";
import { expect, it, vi } from "vitest";
import {
  createTestDb,
  hideProjects,
} from "../../../../packages/core/src/db/testing.ts";
import { workNotifier } from "./runner-delivery.server";
import { forAudience } from "./slack/audience";
import { startFakeSlack } from "./slack/fake-slack";

it("signs a notification containing a link and a stable delivery ID", async () => {
  const request = vi.fn(
    async (_url: URL, _init: RequestInit) =>
      new Response(null, { status: 204 }),
  );
  const secret = "local-webhook-signature-fixture-only";
  const send = workNotifier(
    {
      BETTER_AUTH_URL: "https://zack.example.test",
      ZACK_RUNNER_WEBHOOKS: JSON.stringify({
        fixture: { url: "https://bot.example.test/assigned", secret },
      }),
    },
    request,
  );
  const notice = {
    id: "fixture-notice",
    task: 54,
    delivery: { mode: "webhook", destination: "fixture" },
  } as const;
  await send(notice);
  const [url, init] = request.mock.calls[0];
  const headers = new Headers(init.headers);
  expect(url.href).toBe("https://bot.example.test/assigned");
  expect(JSON.parse(String(init.body))).toEqual({
    event: "task.assigned",
    task: "https://zack.example.test/?t=54",
    id: notice.id,
  });
  const expected = createHmac("sha256", secret)
    .update(`${headers.get("X-Zack-Timestamp")}.${init.body}`)
    .digest("hex");
  expect(headers.get("X-Zack-Signature")).toBe(`sha256=${expected}`);
  expect(headers.get("Idempotency-Key")).toBe(notice.id);
  expect(init.redirect).toBe("error");
});

it("refuses a destination outside the workspace allowlist", async () => {
  const request = vi.fn();
  const send = workNotifier(
    { BETTER_AUTH_URL: "https://zack.example.test" },
    request,
  );
  await expect(
    send({
      id: "fixture",
      task: 1,
      delivery: { mode: "webhook", destination: "unregistered" },
    }),
  ).rejects.toThrow("not configured");
  expect(request).not.toHaveBeenCalled();
});

it("finds the original Slack mention after an ambiguous reply", async () => {
  const database = await createTestDb();
  const slack = await startFakeSlack({
    token: "fixture-slack",
    team: "T001",
    users: {},
  });
  try {
    const send = workNotifier(
      {
        BETTER_AUTH_URL: "https://zack.example.test",
        SLACK_SIGNING_SECRET: "fixture-signing",
        SLACK_BOT_TOKEN: "fixture-slack",
        SLACK_API_BASE_URL: slack.url,
      },
      fetch,
      database.db,
    );
    const [actor] = await database.db
      .insert(schema.actor)
      .values({
        kind: "human",
        role: "owner",
        handle: "sam",
        name: "Sam",
      })
      .returning();
    const ctx = {
      actor,
      db: database.db,
      now: new Date(),
      via: "api" as const,
    };
    await callOp(ctx, "project.create", {
      slug: "workshop",
      name: "Workshop",
      prefix: "SHOP",
    });
    const task = await callOp(ctx, "task.create", {
      title: "Sort tools",
      project: "workshop",
    });
    const notice = {
      id: "fixture-slack-notice",
      task: task.num,
      delivery: { mode: "slack", destination: "C001", slackUser: "U002" },
    } as const;
    slack.loseReplyOnce("chat.postMessage");
    await expect(send(notice)).rejects.toThrow();
    await send(notice);
    expect(slack.called("chat.postMessage")).toHaveLength(1);
    expect(slack.messages("C001")[0].text).toContain("SHOP-1");
    expect(slack.messages("C001")[0].text).toContain(`?t=${task.num}`);
    await hideProjects(database.db);
    const answer = `SHOP-1 Z-${task.num} COVID-19`;
    const card = {
      kind: "action",
      mode: "confirm",
      action: "approve",
      label: "Approve SHOP-1",
    } as const;
    const shared = await forAudience(database.db, actor.id, false, answer, [
      card,
    ]);
    expect(shared.redact(answer)).toBe("… … COVID-19");
    expect(shared.refs.size).toBe(0);
    expect(shared.cards).toEqual([]);
    expect(shared.reply("en")).toBe(
      "… … COVID-19\nContinue in a direct message.",
    );
    expect(shared.reply("de")).toBe(
      "… … COVID-19\nFahre in einer Direktnachricht fort.",
    );
    const prose =
      "Done.SHOP-1 ...shop-1 SHOP-1.pdf SHOP-1.Next SHOP-1@home _SHOP-1_ SHOP-1_v2.pdf my_SHOP-1";
    const ordinary = { ...card, label: "UTF-8 and COVID-19" };
    const mixed = await forAudience(database.db, actor.id, false, prose, [
      ...prose.split(" ").map((label) => ({ ...card, label })),
      { ...ordinary, detail: "SHOP-1.pdf" },
      ordinary,
    ]);
    expect(mixed.redact(prose)).toBe(
      "Done.… ...… ….pdf ….Next …@home _…_ …_v2.pdf my_…",
    );
    expect(mixed.cards).toEqual([ordinary]);
    const dm = await forAudience(database.db, actor.id, true, answer, [card]);
    expect(dm.cards).toEqual([card]);
    expect(dm.reply("en")).toBe(answer);
    expect(dm.refs.get(`Z-${task.num}`)?.key).toBe("SHOP-1");
    await send({ ...notice, id: "hidden-notice" });
    const messages = slack.messages("C001");
    expect(messages).toHaveLength(2);
    expect(messages[1].text).toContain(`Z-${task.num}`);
    expect(messages[1].text).toContain(
      `https://zack.example.test/?t=${task.num}`,
    );
    expect(messages[1].text).not.toContain("SHOP");
  } finally {
    await slack.close();
    await database.close();
  }
}, 30_000);
