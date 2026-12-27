import { randomUUID } from "node:crypto";
import {
  cpSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { eq, sql } from "drizzle-orm";
import { drizzle } from "drizzle-orm/postgres-js";
import { migrate } from "drizzle-orm/postgres-js/migrator";
import postgres from "postgres";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { memberRole } from "../src/acl/install.ts";
import {
  createDb,
  type Db,
  migrationsFolder,
  resultRows,
} from "../src/db/index.ts";
import { oursMigrations } from "../src/db/ours.ts";
import * as s from "../src/db/schema.ts";
import { lineFile, telegramLink } from "../src/db/schema-ours.ts";
import { createTestDb } from "../src/db/testing.ts";
import { maxFileSize } from "../src/file-limit.ts";
import { fileSize, getFile } from "../src/files.ts";
import { makeLineCredential, unlink } from "../src/line.ts";
import {
  bindLineFiles,
  deleteExpiredLineFiles,
  type LineUpload,
  lineFileBytes,
  lineFileMetadata,
  maxIncomingFileSize,
  stageLineFile,
} from "../src/line-files.ts";
import { callOp } from "../src/ops/index.ts";
import { dmChannel, sendRelayMessage } from "../src/relay.ts";

const now = new Date("2026-01-01T12:30:00Z");
const hour = 3_600_000;
const later = (ms: number) => new Date(+now + ms);
let test: Awaited<ReturnType<typeof createTestDb>>;
beforeAll(async () => {
  test = await createTestDb();
});
afterAll(() => test.close());

async function pair(db: Db) {
  const [member] = await db
    .insert(s.actor)
    .values({
      kind: "human",
      handle: randomUUID(),
      name: "Member",
    })
    .returning();
  const [agent, other] = await db
    .insert(s.actor)
    .values(
      ["First", "Second"].map((name) => ({
        kind: "agent" as const,
        handle: randomUUID(),
        name,
        ownerId: member.id,
      })),
    )
    .returning();
  const [link] = await db
    .insert(telegramLink)
    .values({
      chatId: randomUUID(),
      name: "Chat",
      actorId: member.id,
      linkedAt: now.toISOString(),
      placeAt: now.toISOString(),
      placeId: randomUUID(),
    })
    .returning();
  const scope = {
    memberId: member.id,
    agentId: agent.id,
    linkId: link.id,
    direction: "in" as const,
  };
  const upload: LineUpload = {
    ...scope,
    ref: "a.42",
    part: "9",
    name: "folder/sub\\paper.pdf",
    mime: "application/pdf",
    kind: "document",
    data: Buffer.from([0, 255, 48]),
  };
  return { member, agent, other, scope, upload, ctx: { db, now } };
}

async function notice(db: Db, upload: LineUpload, parts = upload.part) {
  const { memberId, agentId, linkId, direction, ref } = upload;
  const incoming = direction === "in";
  const [dm] = await db
    .insert(s.relayMessage)
    .values({
      channel: dmChannel(memberId, agentId),
      senderId: incoming ? memberId : agentId,
      recipientId: incoming ? agentId : memberId,
      body: "A file.",
      createdAt: later(1000).toISOString(),
      metadata: {
        via: incoming ? "telegram" : "line",
        link: linkId,
        ref,
        files: "1",
        parts,
      },
    })
    .returning();
  return { memberId, agentId, linkId, messageId: dm.id, direction, ref };
}

const item = (id: string, part = "9") => ({
  id,
  part,
  caption: "",
  forwarded: false,
});

async function isolated(db: Db, fixture?: Awaited<ReturnType<typeof pair>>) {
  const { ctx, member, agent, other, upload } = fixture ?? (await pair(db));
  const { id } = await stageLineFile(ctx, upload);
  const dm = await notice(db, upload);
  await bindLineFiles(ctx, dm, [item(id)]);
  expect(await lineFileBytes(ctx, dm, id)).toEqual(upload.data);
  for (const actor of [member, agent, other]) {
    const caller = { ...ctx, actor, via: "api" as const };
    expect(await fileSize(caller, id)).toBe(0);
    await expect(getFile(caller, id)).rejects.toMatchObject({
      code: "not_found",
    });
  }
  expect(
    await db.select({ id: s.file.id }).from(s.file).where(eq(s.file.id, id)),
  ).toEqual([]);
  expect(
    await db
      .select({ id: s.event.id })
      .from(s.event)
      .where(eq(s.event.entityId, id)),
  ).toEqual([]);
  expect(
    resultRows(
      await db.execute(
        sql`select has_table_privilege(${memberRole}, 'ours_line_file', 'select,insert,update,delete') as allowed`,
      ),
    ),
  ).toEqual([{ allowed: false }]);
}

it("keeps a fresh database's line files out of uploads, history and member queries", () =>
  isolated(test.db));

it("returns only a receipt at upload and lists an album in part order without bytes", async () => {
  const { ctx, upload } = await pair(test.db);
  const [first, second] = await Promise.all([
    stageLineFile(ctx, upload),
    stageLineFile(ctx, { ...upload, part: "10", name: "\u202e\u0001" }),
  ]);
  expect(first).toEqual({ id: expect.any(String), size: 3 });
  const dm = await notice(ctx.db, upload, "9,10");
  await expect(lineFileBytes(ctx, dm, first.id)).rejects.toMatchObject({
    reason: "unknown",
  });
  await expect(lineFileMetadata(ctx, dm)).rejects.toMatchObject({
    reason: "unknown",
  });
  const entries = [
    item(second.id, "10"),
    { ...item(first.id), caption: "token=0123456789", forwarded: true },
  ];
  expect(await bindLineFiles(ctx, dm, entries)).toEqual({ redacted: true });
  const queries = await test.statements(async () => {
    const { files } = await lineFileMetadata(ctx, dm);
    expect(files).toEqual([
      {
        ...entries[1],
        name: "paper.pdf",
        caption: "[redacted]",
        kind: upload.kind,
        mime: upload.mime,
        size: 3,
      },
      {
        ...entries[0],
        name: "file",
        kind: upload.kind,
        mime: upload.mime,
        size: 3,
      },
    ]);
  });
  expect(queries).toHaveLength(1);
  expect(queries[0]).not.toMatch(/"data"|\*/);
});

const unknown = { reason: "unknown" };
const expired = { reason: "file_expired" };

it("reuses only the same bytes and metadata for the same agent", async () => {
  const { ctx, upload, other } = await pair(test.db);
  const first = await stageLineFile(ctx, upload);
  expect(await stageLineFile({ ...ctx, now: later(6000) }, upload)).toEqual(
    first,
  );
  for (const change of [
    { data: Buffer.from([0, 255, 47]) },
    { mime: "text/plain" },
    { kind: "photo" as const },
    { name: "other" },
    { agentId: other.id },
  ])
    await expect(
      stageLineFile(ctx, { ...upload, ...change }),
    ).rejects.toMatchObject(unknown);
  await expect(
    stageLineFile({ ...ctx, now: later(hour) }, upload),
  ).rejects.toMatchObject(expired);
});

it("rejects size violations and keeps database errors private", async () => {
  const { ctx, upload } = await pair(test.db);
  for (const [direction, limit] of [
    ["in", maxIncomingFileSize],
    ["out", maxFileSize],
  ] as const) {
    for (const size of [0, limit + 1])
      await expect(
        stageLineFile(ctx, {
          ...upload,
          direction,
          part: "1",
          data: Buffer.alloc(size),
        }),
      ).rejects.toMatchObject({ reason: "file_size" });
  }
  const { memberId: _, ...row } = upload;
  await expect(
    ctx.db
      .insert(lineFile)
      .values({ ...row, size: 2, expiresAt: now.toISOString() }),
  ).rejects.toMatchObject({ cause: { code: "23514" } });
  await expect(
    stageLineFile(ctx, {
      ...upload,
      mime: "bad\0mime",
      kind: "invalid" as "photo",
    }),
  ).rejects.toMatchObject({
    reason: "internal",
    message: "Could not store the file.",
  });
});

it("rejects the wrong member, agent, link, direction and message even without project rules", async () => {
  const { ctx, upload, agent, other, member } = await pair(test.db);
  const foreign = await pair(ctx.db);
  vi.stubEnv("ZACK_ACL", "off");
  try {
    await expect(
      stageLineFile(ctx, { ...upload, agentId: foreign.agent.id }),
    ).rejects.toMatchObject(unknown);
    const { id } = await stageLineFile(ctx, upload);
    const dm = await notice(ctx.db, upload);
    const wrong = await notice(ctx.db, { ...upload, agentId: other.id });
    await expect(bindLineFiles(ctx, wrong, [item(id)])).rejects.toMatchObject(
      unknown,
    );
    await expect(
      bindLineFiles(ctx, { ...dm, messageId: wrong.messageId }, [item(id)]),
    ).rejects.toMatchObject(unknown);
    await bindLineFiles(ctx, dm, [item(id)]);
    await expect(bindLineFiles(ctx, dm, [item(id)])).rejects.toMatchObject(
      unknown,
    );
    await expect(lineFileBytes(ctx, dm, randomUUID())).rejects.toMatchObject(
      unknown,
    );
    const denied = async (scope: typeof dm) => {
      await expect(lineFileBytes(ctx, scope, id)).rejects.toMatchObject(
        unknown,
      );
      await expect(lineFileMetadata(ctx, scope)).rejects.toMatchObject(unknown);
    };
    await denied({ ...dm, memberId: foreign.member.id });
    await denied({ ...dm, linkId: foreign.scope.linkId });
    await denied({ ...dm, agentId: other.id });
    await denied({ ...dm, direction: "out" });
    await denied(wrong);
    const edit = (id: string, set: Partial<typeof s.actor.$inferSelect>) =>
      ctx.db.update(s.actor).set(set).where(eq(s.actor.id, id));
    await edit(agent.id, { ownerId: foreign.member.id });
    await denied(dm);
    await edit(agent.id, { ownerId: member.id, disabledAt: now.toISOString() });
    await denied(dm);
    await edit(agent.id, { disabledAt: null });
    await edit(member.id, { removedAt: now.toISOString() });
    await denied(dm);
  } finally {
    vi.unstubAllEnvs();
  }
});

it("requires a real direct message with the right door, link, ref and parts", async () => {
  const { ctx, upload } = await pair(test.db);
  const { id } = await stageLineFile(ctx, upload);
  const dm = await notice(ctx.db, upload);
  await bindLineFiles(ctx, dm, [item(id)]);
  const [row] = await ctx.db
    .select()
    .from(s.relayMessage)
    .where(eq(s.relayMessage.id, dm.messageId));
  const changes: Record<string, string>[] = [
    { via: "api" },
    { link: randomUUID() },
    { ref: "else" },
    { files: "0" },
  ];
  for (const patch of changes) {
    await ctx.db
      .update(s.relayMessage)
      .set({ metadata: { ...row.metadata, ...patch } })
      .where(eq(s.relayMessage.id, dm.messageId));
    await expect(lineFileBytes(ctx, dm, id)).rejects.toMatchObject(unknown);
  }
  await ctx.db
    .update(s.relayMessage)
    .set({ metadata: row.metadata, channel: "room:team" })
    .where(eq(s.relayMessage.id, dm.messageId));
  await expect(lineFileMetadata(ctx, dm)).rejects.toMatchObject(unknown);
});

it("binds all or none and never exposes part of an album", async () => {
  const { ctx, upload } = await pair(test.db);
  const first = await stageLineFile(ctx, upload);
  const second = await stageLineFile(ctx, { ...upload, part: "10" });
  const dm = await notice(ctx.db, upload, "9,10");
  await expect(bindLineFiles(ctx, dm, [item(first.id)])).rejects.toMatchObject(
    unknown,
  );
  await expect(
    bindLineFiles(ctx, dm, [item(first.id), item(first.id, "10")]),
  ).rejects.toMatchObject(unknown);
  await expect(
    bindLineFiles(ctx, dm, [
      item(first.id),
      item(second.id, "10"),
      item(first.id),
    ]),
  ).rejects.toMatchObject(unknown);
  const items = [item(first.id), item(second.id, "10")];
  await expect(
    bindLineFiles({ ...ctx, now: later(hour) }, dm, items),
  ).rejects.toMatchObject(expired);
  await bindLineFiles({ ...ctx, now: later(hour - 1) }, dm, items);
  await ctx.db.delete(lineFile).where(eq(lineFile.id, second.id));
  await expect(lineFileMetadata(ctx, dm)).rejects.toMatchObject(unknown);
});

const present = async (db: Db, id: string) =>
  (
    await db
      .select({ id: lineFile.id })
      .from(lineFile)
      .where(eq(lineFile.id, id))
  ).length === 1;

it("refuses exactly at expiry, even before sweeping, and keeps the notice", async () => {
  const { ctx, upload } = await pair(test.db);
  const staged = await stageLineFile(ctx, upload);
  const outbound = {
    ...upload,
    direction: "out" as const,
    part: "1",
    ref: `${randomUUID()}.file`,
  };
  const { id } = await stageLineFile(ctx, outbound);
  const dm = await notice(ctx.db, outbound);
  await bindLineFiles(ctx, dm, [item(id, "1")]);
  await deleteExpiredLineFiles(ctx.db, later(hour - 1));
  expect(await present(ctx.db, staged.id)).toBe(true);
  await deleteExpiredLineFiles(ctx.db, later(hour));
  expect(await present(ctx.db, staged.id)).toBe(false);
  const until = 24 * hour + 1000;
  const before = { ...ctx, now: later(until - 1) };
  const stop = { ...ctx, now: later(until) };
  const bot = { ...dm, direction: "out" as const, agentId: undefined };
  expect((await lineFileMetadata(before, bot)).expiresAt).toBe(
    stop.now.toISOString(),
  );
  expect(await lineFileBytes(before, bot, id)).toEqual(upload.data);
  await expect(lineFileBytes(stop, bot, id)).rejects.toMatchObject(expired);
  await expect(lineFileMetadata(stop, bot)).rejects.toMatchObject(expired);
  expect(await present(ctx.db, id)).toBe(true);
  await deleteExpiredLineFiles(ctx.db, stop.now);
  expect(await present(ctx.db, id)).toBe(false);
  await expect(lineFileMetadata(stop, bot)).rejects.toMatchObject(expired);
});

it("cascades from either endpoint and from the message", async () => {
  const { db } = test;
  for (const table of [s.relayMessage, s.actor, telegramLink]) {
    const { ctx, upload } = await pair(db);
    const { id } = await stageLineFile(ctx, upload);
    const dm = await notice(db, upload);
    await bindLineFiles(ctx, dm, [item(id)]);
    const staged = await stageLineFile(ctx, { ...upload, part: "10" });
    const key =
      table === s.actor
        ? dm.agentId
        : table === telegramLink
          ? dm.linkId
          : dm.messageId;
    await db.delete(table).where(eq(table.id, key));
    expect(await present(db, id)).toBe(false);
    expect(await present(db, staged.id)).toBe(table === s.relayMessage);
  }
});

it("removes staged and bound rows on credential replacement", async () => {
  const { ctx, upload } = await pair(test.db);
  const { id } = await stageLineFile(ctx, upload);
  const dm = await notice(ctx.db, upload);
  await bindLineFiles(ctx, dm, [item(id)]);
  const staged = await stageLineFile(ctx, { ...upload, part: "10" });
  await ctx.db.transaction((tx) => makeLineCredential(tx, now));
  expect(await present(ctx.db, id)).toBe(false);
  expect(await present(ctx.db, staged.id)).toBe(false);
});

const admin = process.env.ZACK_TEST_POSTGRES_URL;

async function withPostgres(
  run: (connection: ReturnType<typeof createDb>, url: string) => Promise<void>,
) {
  const name = `line_test_${randomUUID().replaceAll("-", "")}`;
  const root = postgres(admin as string, { max: 1, onnotice: () => {} });
  const url = new URL(admin as string);
  url.pathname = `/${name}`;
  const connection = createDb(url.href);
  try {
    await root.unsafe(`create database ${name}`);
    await run(connection, url.href);
  } finally {
    await connection.close();
    await root.unsafe(`drop database if exists ${name} with (force)`);
    await root.end();
  }
}

it.skipIf(!admin)(
  "upgrades an existing link without making its files ordinary uploads",
  () =>
    withPostgres(async (connection, url) => {
      const old = mkdtempSync(join(tmpdir(), "line-migrations-"));
      const client = postgres(url, { max: 1, onnotice: () => {} });
      try {
        const ours = oursMigrations(migrationsFolder);
        cpSync(ours.migrationsFolder, old, { recursive: true });
        const journal = join(old, "meta", "_journal.json");
        const data = JSON.parse(readFileSync(journal, "utf8"));
        const at = data.entries.findIndex(({ tag }: { tag: string }) =>
          tag.endsWith("_line_files"),
        );
        expect(at).toBeGreaterThan(0);
        data.entries.length = at;
        writeFileSync(journal, JSON.stringify(data));
        await migrate(drizzle(client), { migrationsFolder });
        await migrate(drizzle(client), { ...ours, migrationsFolder: old });
        expect(
          await client`select to_regclass('ours_line_file') as name`,
        ).toMatchObject([{ name: null }]);
      } finally {
        await client.end();
        rmSync(old, { recursive: true, force: true });
      }
      const existing = await pair(connection.db);
      await connection.migrate();
      await isolated(connection.db, existing);
    }),
  60000,
);

async function waitsForLock(db: Db) {
  await vi.waitFor(
    async () => {
      const [row] = resultRows<{ waiting: boolean }>(
        await db.execute(sql`
      select exists (select from pg_stat_activity
        where datname = current_database() and wait_event_type = 'Lock') as waiting`),
      );
      expect(row.waiting).toBe(true);
    },
    { timeout: 5000 },
  );
}

it.skipIf(!admin)(
  "isolates a fresh server and serializes staging with unlink in either order",
  () =>
    withPostgres(async (connection) => {
      await connection.migrate();
      const { db } = connection;
      await isolated(db);
      const { ctx, upload } = await pair(db);
      const { put } = await db.transaction(async (tx) => {
        await unlink({ ...ctx, db: tx }, upload.memberId, upload.linkId);
        // Watch it at once: it can fail before the outer write returns.
        const put = expect(stageLineFile(ctx, upload)).rejects.toMatchObject(
          unknown,
        );
        await waitsForLock(db);
        return { put };
      });
      await put;
      const next = await pair(db);
      const { id, end } = await db.transaction(async (tx) => {
        const receipt = await stageLineFile({ ...ctx, db: tx }, next.upload);
        const end = unlink(ctx, next.upload.memberId, next.upload.linkId);
        await waitsForLock(db);
        return { id: receipt.id, end };
      });
      await end;
      expect(await present(db, id)).toBe(false);
    }),
  60000,
);

it.skipIf(!admin)(
  "lets another agent write to the same member during an outgoing upload",
  () =>
    withPostgres(async (connection) => {
      await connection.migrate();
      const { db } = connection;
      const { ctx, upload, agent, other, member } = await pair(db);
      const staged = Promise.withResolvers<void>();
      const locked = Promise.withResolvers<void>();
      const send = (db: Db, actor: typeof agent) =>
        sendRelayMessage(
          { ...ctx, db, actor, via: "api" },
          { channel: dmChannel(actor.id, member.id), body: "Notice." },
        );
      // Pause after staging. Another DM takes the relay lock before its
      // foreign key check on the recipient. Both writes must finish.
      const results = await Promise.allSettled([
        db.transaction(async (tx) => {
          await stageLineFile(
            { ...ctx, db: tx },
            {
              ...upload,
              direction: "out",
              part: "1",
              ref: "out",
            },
          );
          staged.resolve();
          await locked.promise;
          return send(tx, agent);
        }),
        db.transaction(async (tx) => {
          await staged.promise;
          await tx.execute(
            sql`select pg_advisory_xact_lock(hashtext('zack.relay'), 0)`,
          );
          locked.resolve();
          return send(tx, other);
        }),
      ]);
      for (const result of results) {
        if (result.status === "rejected") throw result.reason;
        expect(result.value.id).toBeTruthy();
      }
    }),
  60000,
);

it("erases private rows on removal even when the actor stays for history", async () => {
  const { db } = test;
  const [owner] = await db
    .insert(s.actor)
    .values({
      kind: "human",
      role: "owner",
      handle: randomUUID(),
      name: "Owner",
    })
    .returning();
  const caller = { db, actor: owner, now, via: "api" as const };
  for (const op of ["agent.delete", "person.remove"] as const) {
    const { member, agent, ctx, upload } = await pair(db);
    const target = op === "agent.delete" ? agent : member;
    await db
      .insert(s.task)
      .values({ title: "History", creatorId: target.id, status: "done" });
    const { id } = await stageLineFile(ctx, upload);
    const dm = await notice(db, upload);
    await bindLineFiles(ctx, dm, [item(id)]);
    const staged = await stageLineFile(ctx, { ...upload, part: "10" });
    await callOp(caller, op, { handle: target.handle, dryRun: true });
    expect(await present(db, id)).toBe(true);
    await callOp(caller, op, { handle: target.handle });
    const [row] = await db
      .select()
      .from(s.actor)
      .where(eq(s.actor.id, target.id));
    expect(row.removedAt).toBeTruthy();
    expect(await present(db, id)).toBe(false);
    expect(await present(db, staged.id)).toBe(false);
  }
});
