import { randomUUID } from "node:crypto";
import {
  type Actor,
  callOp,
  EventBus,
  type OpContext,
  type OpInput,
  type OpName,
  provisionActor,
  schema,
} from "@zack/core";
import { enableTestAreas } from "@zack/core/testing";
import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import {
  createDb,
  resultRows,
  writeTransaction,
} from "../../../../packages/core/src/db/index";
import { makeLineCredential } from "../../../../packages/core/src/line";
import { chat, doorOf } from "./line-test";

/**
 * Calls of the bot that cross a replacement of its credential. The built-in
 * test database has one connection, so this needs a real server: it runs when
 * ZACK_TEST_POSTGRES_URL names one where this user may create databases.
 */
const admin = process.env.ZACK_TEST_POSTGRES_URL;

describe.skipIf(!admin)("the Telegram line on many connections", () => {
  const name = `zack_line_${randomUUID().replaceAll("-", "")}`;
  const server = admin ? createDb(admin) : undefined;
  let connection: ReturnType<typeof createDb>;
  const bus = new EventBus();
  const { post, listen, request } = doorOf(() => ({ db: connection.db, bus }));
  const op = <N extends OpName>(actor: Actor, name: N, input: OpInput<N>) =>
    callOp(
      {
        db: connection.db,
        bus,
        actor,
        via: "ui",
        now: new Date(),
      } as OpContext,
      name,
      input,
    );

  beforeAll(async () => {
    vi.stubEnv("BETTER_AUTH_URL", "https://zack.example.test");
    vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret-00");
    await server?.db.execute(sql.raw(`create database ${name}`));
    const target = new URL(admin as string);
    target.pathname = `/${name}`;
    connection = createDb(target.href);
    await connection.migrate();
  }, 60_000);
  afterAll(async () => {
    vi.unstubAllEnvs();
    await connection?.close();
    await server?.db.execute(sql.raw(`drop database ${name} with (force)`));
    await server?.close();
  });

  it("writes nothing for calls that waited while the credential was replaced", async () => {
    const { db } = connection;
    const users = await db
      .insert(schema.user)
      .values(
        ["ada", "mia", "leo"].map((id) => ({
          id,
          name: id,
          email: `${id}@example.test`,
        })),
      )
      .returning();
    const [ada, mia, leo] = [
      await provisionActor(db, users[0]),
      await provisionActor(db, users[1]),
      await provisionActor(db, users[2]),
    ];
    await enableTestAreas(db);
    await op(mia, "agent.create", { handle: "desk" });
    const { token } = await op(mia, "token.create", {
      name: "Test",
      actor: "desk",
    });
    const old = (await op(ada, "line.credential", {})).secret;
    await post(old, "bot", { username: "example_zack_bot" });
    const codeFor = async (who: Actor) =>
      new URL((await op(who, "line.connect", {})).link).searchParams.get(
        "start",
      );
    const mias = chat("700100200");
    await post(old, "link", {
      chat: mias,
      code: await codeFor(mia),
      name: "Mia",
    });
    const desk = await listen(token, "agent/stream?instance=test-instance-1");
    const { id } = (await post(token, "agent/answer", { ref: "1", text: "Hi" }))
      .data;
    const code = await codeFor(leo);

    // Every call has passed its checks and waits for the replacement.
    let calls: ReturnType<typeof post>[] = [];
    let stream: Promise<Response> | undefined;
    await writeTransaction(db, async (tx) => {
      await makeLineCredential(tx, new Date());
      calls = [
        post(old, "bot", { username: "thief_bot" }),
        post(old, "link", { chat: chat("700100666"), code, name: "Leo" }),
        post(old, "send", { chat: mias, ref: "2", text: "Too late" }),
        post(old, "delivered", { chat: mias, id }),
        post(old, "settings", { chat: mias, set: { from: "05:00" } }),
      ];
      stream = request(old, "stream");
      await vi.waitFor(
        async () => {
          const [{ waiting }] = resultRows<{ waiting: number }>(
            await db.execute(
              sql`select count(*)::int as waiting from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'`,
            ),
          );
          expect(waiting).toBe(calls.length + 1);
        },
        { timeout: 10_000 },
      );
    });

    const answers = await Promise.all(calls);
    expect(answers.map(({ status, error }) => [status, error?.reason])).toEqual(
      [
        [401, "credential"],
        [401, "credential"],
        [403, "not_linked"],
        [403, "not_linked"],
        [403, "not_linked"],
      ],
    );
    // The stream ends without a word about anybody.
    expect(await (await stream)?.text()).not.toContain("event:");
    expect(await op(ada, "line.show", {})).toMatchObject({
      bot: null,
      credential: { seenAt: null, connected: false },
    });
    expect((await op(leo, "line.show", {})).account).toBeNull();
    const messages = await db
      .select({ body: schema.relayMessage.body })
      .from(schema.relayMessage);
    expect(messages).toEqual([{ body: "Hi" }]);
    expect(
      await db
        .select()
        .from(schema.relayUnread)
        .where(eq(schema.relayUnread.messageId, id)),
    ).toHaveLength(1);
    expect(desk.texts()).toEqual([]);
    await desk.close();
  });

  it("serializes group retries and checks the credential after the write lock", async () => {
    const { db } = connection;
    const [user] = await db
      .insert(schema.user)
      .values({
        id: "account",
        name: "Account",
        email: "account@example.test",
      })
      .returning();
    const person = await provisionActor(db, user);
    await enableTestAreas(db);
    await op(person, "agent.create", { handle: "helper" });
    const { token } = await op(person, "token.create", {
      name: "Test",
      actor: "helper",
    });
    const { credential } = await writeTransaction(db, (tx) =>
      makeLineCredential(tx, new Date()),
    );
    const bot = (path: string, body: unknown) => post(credential, path, body);
    await bot("bot", { username: "example_bot" });
    const home = chat("303");
    const code = new URL(
      (await op(person, "line.connect", {})).link,
    ).searchParams.get("start");
    await bot("link", { chat: home, code, name: "Account" });
    const listener = await listen(
      token,
      "agent/stream?instance=group-test&files=1&events=1&work=1",
    );
    try {
      const setup = await bot("work/link", {
        chat: home,
        group: "-10",
        title: "Group",
        agent: "helper",
      });
      const input = {
        chat: home,
        link: setup.data.link,
        ref: "1",
        text: "request",
      };
      const replies = await Promise.all(
        Array.from({ length: 4 }, () => bot("work/send", input)),
      );
      const { run } = replies[0].data;
      expect(replies.map((r) => r.data)).toEqual(
        Array(4).fill({ run, online: true }),
      );
      await listener.until(() => listener.of("work").length === 1);
      const answers = await Promise.all(
        ["first", "second"].map((text) =>
          post(token, "agent/work/answer", { run, parts: [{ text }] }),
        ),
      );
      expect(answers.map((r) => r.data)).toEqual([
        { accepted: true },
        { accepted: true },
      ]);
      const stream = await listen(credential, "stream?events=1&work=1");
      await stream.until(() => stream.of("workAnswer").length === 1);
      expect(stream.of("workAnswer")[0].parts).toEqual([
        { text: expect.stringMatching(/^(first|second)$/) },
      ]);
      await stream.close();
      let stale: ReturnType<typeof post> | undefined;
      await writeTransaction(db, async (tx) => {
        await makeLineCredential(tx, new Date());
        stale = bot("work/send", { ...input, ref: "2" });
        await vi.waitFor(
          async () => {
            const rows = resultRows(
              await db.execute(
                sql`select 1 from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'`,
              ),
            );
            expect(rows).toHaveLength(1);
          },
          { timeout: 10_000 },
        );
      });
      expect(await stale).toMatchObject({
        status: 401,
        error: { reason: "credential" },
      });
      expect(listener.of("work")).toHaveLength(1);
      expect(
        resultRows(await db.execute(sql`select id from ours_line_work`)),
      ).toEqual([]);
    } finally {
      await listener.close();
    }
  });
});
