import { randomUUID } from "node:crypto";
import { eq } from "drizzle-orm";
import { afterAll, afterEach, beforeAll, expect, it } from "vitest";
import type { LiveEvent } from "../src/contract.ts";
import * as s from "../src/db/schema.ts";
import { lineAgent, lineFile, telegramLink } from "../src/db/schema-ours.ts";
import { createTestDb } from "../src/db/testing.ts";
import { EventBus } from "../src/events.ts";
import {
  aboutMessage,
  forAgent,
  forMember,
  lineOpen,
  lineTiming,
  placeOf,
  sendToAgent,
  sendToPerson,
  startListening,
} from "../src/line.ts";
import {
  answerLineFile,
  answerLineText,
  prepareLineFiles,
  putLineFile,
  sendLineFiles,
} from "../src/line-file-messages.ts";
import { deleteExpiredLineFiles, lineFileBytes } from "../src/line-files.ts";
import { dmChannel, readRelayMessage, sendRelayMessage } from "../src/relay.ts";

let test: Awaited<ReturnType<typeof createTestDb>>;
beforeAll(async () => {
  lineTiming.startedAt = 0;
  test = await createTestDb();
});
afterAll(() => test.close());
afterEach(() => {
  lineOpen.bot = undefined;
  lineOpen.agents.clear();
  lineOpen.returned.clear();
});

const open = { instance: "test", files: true, close() {} };
const file = {
  name: "private.pdf",
  mime: "application/pdf",
  kind: "document" as const,
  data: Buffer.from("private bytes"),
};
const unknown = { reason: "unknown" };
const unavailable = { reason: "files_unavailable" };

async function setup() {
  const { db } = test;
  const now = new Date();
  const ctx = { db, now, bus: new EventBus(), background: test.background };
  const events: LiveEvent[] = [];
  ctx.bus.subscribe((event) => events.push(event));
  const [member] = await db
    .insert(s.actor)
    .values({ kind: "human", handle: randomUUID(), name: "Member" })
    .returning();
  const [agent, other] = await db
    .insert(s.actor)
    .values(
      ["One", "Two"].map((name) => ({
        kind: "agent" as const,
        name,
        handle: randomUUID(),
        ownerId: member.id,
      })),
    )
    .returning();
  const listener = { agent, person: member };
  const { place } = await startListening(ctx, listener);
  await startListening(ctx, { agent: other, person: member });
  const [link] = await db
    .insert(telegramLink)
    .values({
      chatId: randomUUID(),
      name: "Chat",
      actorId: member.id,
      agentId: agent.id,
      linkedAt: now.toISOString(),
      placeAt: now.toISOString(),
      placeId: randomUUID(),
    })
    .returning();
  lineOpen.agents.set(agent.id, open);
  lineOpen.agents.set(other.id, open);
  lineOpen.bot = open;
  const linked = { link, member };
  const options = { files: true, enabled: true, linkId: link.id };
  const turn = { ref: "a.42", linkId: link.id, agentId: agent.id };
  const prepare = { ref: turn.ref, linkId: link.id, parts: ["10", "9"] };
  const stage = async (part: string) => {
    const { id } = await putLineFile(ctx, linked, { ...file, ...turn, part });
    return {
      id,
      part,
      caption: part === "9" ? "token=0123456789" : "private caption",
      forwarded: part === "10",
    };
  };
  const album = async () => ({
    ...turn,
    items: [await stage("10"), await stage("9")],
  });
  const answer = (replyTo: string) => ({
    ...file,
    linkId: link.id,
    replyTo,
    ref: `${replyTo}.file`,
  });
  const text = (replyTo: string) => ({
    text: "Scoped answer",
    linkId: link.id,
    replyTo,
    ref: `${replyTo}.1`,
  });
  return {
    ctx,
    db,
    agent,
    other,
    member,
    listener,
    linked,
    link,
    place,
    events,
    options,
    turn,
    prepare,
    stage,
    album,
    answer,
    text,
  };
}

it("commits an ordered album and publishes one notice after binding, even on concurrent retries", async () => {
  const {
    ctx,
    db,
    agent,
    linked,
    member,
    listener,
    place,
    events,
    options,
    prepare,
    album,
  } = await setup();
  expect(await prepareLineFiles(ctx, linked, prepare)).toEqual({
    agentId: agent.id,
  });
  const input = await album();
  const seen: Promise<unknown>[] = [];
  ctx.bus.subscribe(({ id }) => {
    seen.push(
      db
        .select({ part: lineFile.part })
        .from(lineFile)
        .where(eq(lineFile.messageId, id))
        .then((rows) => rows.map((row) => row.part).sort()),
    );
  });
  const [receipt, again] = await Promise.all([
    sendLineFiles(ctx, linked, input),
    sendLineFiles(ctx, linked, input),
  ]);
  expect(receipt).toEqual(again);
  expect(receipt).toMatchObject({
    agent: { handle: agent.handle },
    parts: ["9", "10"],
    redacted: true,
  });
  expect(events).toHaveLength(1);
  expect(await Promise.all(seen)).toEqual([["10", "9"]]);
  const [dm] = await db
    .select()
    .from(s.relayMessage)
    .where(eq(s.relayMessage.senderId, member.id));
  expect(dm.metadata).toEqual({
    via: "telegram",
    ref: "a.42",
    link: linked.link.id,
    files: "1",
    parts: "9,10",
  });
  expect(dm.body).toBe(
    "File attachment. If it is missing, please ask for it again.",
  );
  const signals = await db
    .select()
    .from(s.agentSignal)
    .where(eq(s.agentSignal.agentId, agent.id));
  expect(signals).toHaveLength(1);
  expect(JSON.stringify({ events, dm, signals })).not.toMatch(
    /private|0123456789/,
  );
  expect(await aboutMessage(db, linked, dm.id)).toMatchObject({ ref: "9" });
  const page = await forAgent(db, listener, place, {
    ...options,
    events: true,
  });
  expect(page.messages[0].data.chat).toBe("private");
  const legacy = await forAgent(db, listener, place, options);
  expect(legacy.messages[0].data).not.toHaveProperty("chat");
  expect(page.messages.map((m) => m.data)).toMatchObject([
    {
      id: dm.id,
      text: dm.body,
      linkId: linked.link.id,
      expiresAt: expect.any(String),
      files: [
        { part: "9", caption: "[redacted]", forwarded: false },
        { part: "10", caption: "private caption", forwarded: true },
      ],
    },
  ]);
});

it("rolls back notice, signals and bindings if a part fails", async () => {
  const { ctx, db, agent, linked, member, events, album } = await setup();
  const input = await album();
  input.items[1].id = randomUUID();
  await expect(sendLineFiles(ctx, linked, input)).rejects.toMatchObject(
    unknown,
  );
  expect(events).toEqual([]);
  expect(
    await db
      .select()
      .from(s.relayMessage)
      .where(eq(s.relayMessage.senderId, member.id)),
  ).toEqual([]);
  expect(
    await db
      .select()
      .from(s.agentSignal)
      .where(eq(s.agentSignal.agentId, agent.id)),
  ).toEqual([]);
  expect(
    await db
      .select({ id: lineFile.messageId })
      .from(lineFile)
      .where(eq(lineFile.linkId, linked.link.id)),
  ).toEqual([{ id: null }, { id: null }]);
});

it("pins staged parts and replies by agent id through renames and settings changes", async () => {
  const {
    ctx,
    db,
    agent,
    other,
    linked,
    link,
    stage,
    turn,
    prepare,
    answer,
    listener,
  } = await setup();
  const first = await stage("10");
  await db
    .update(s.actor)
    .set({ handle: "renamed" })
    .where(eq(s.actor.id, agent.id));
  await db
    .update(telegramLink)
    .set({ agentId: other.id })
    .where(eq(telegramLink.id, link.id));
  expect(await prepareLineFiles(ctx, linked, prepare)).toEqual({
    agentId: agent.id,
  });
  await expect(
    putLineFile(ctx, linked, {
      ...file,
      ...turn,
      part: "9",
      agentId: other.id,
    }),
  ).rejects.toMatchObject(unknown);
  const input = { ...turn, items: [first, await stage("9")] };
  await expect(
    sendLineFiles(ctx, linked, { ...input, agentId: other.id }),
  ).rejects.toMatchObject(unknown);
  const sent = await sendLineFiles(ctx, linked, input);
  expect(sent.agent.handle).toBe("renamed");
  const returned = await answerLineFile(ctx, listener, answer(sent.id));
  const next = { ref: "12", parts: ["12"], linkId: link.id };
  expect(await prepareLineFiles(ctx, linked, next)).toEqual({
    agentId: other.id,
  });
  for (const reply of [{ replyPart: "10" }, { replyTo: returned.id }]) {
    expect(await prepareLineFiles(ctx, linked, { ...next, ...reply })).toEqual({
      agentId: agent.id,
      replyTo: "replyTo" in reply ? returned.id : sent.id,
    });
  }
  await expect(
    prepareLineFiles(ctx, linked, {
      ...next,
      replyTo: returned.id,
      replyPart: "10",
    }),
  ).rejects.toMatchObject(unknown);
  await expect(
    prepareLineFiles(ctx, linked, { ...next, replyPart: "777" }),
  ).rejects.toMatchObject(unknown);
  await expect(
    sendToAgent(ctx, linked, { ref: "13", text: "More", replyTo: returned.id }),
  ).resolves.toMatchObject({ agent: { handle: "renamed" } });
  expect(
    await prepareLineFiles(ctx, linked, { ...next, replyPart: "13" }),
  ).toMatchObject({ agentId: agent.id });
  await db
    .update(s.actor)
    .set({ handle: "latest" })
    .where(eq(s.actor.id, agent.id));
  lineOpen.agents.clear();
  for (const parts of [["10"], ["9", "10", "11"]]) {
    expect(
      await prepareLineFiles(ctx, linked, { ...prepare, parts }),
    ).toMatchObject({
      id: sent.id,
      agent: { handle: "latest" },
      parts: ["9", "10"],
    });
  }
  expect(await sendLineFiles(ctx, linked, input)).toMatchObject({
    id: sent.id,
    agent: { handle: "latest" },
  });
});

it("requires capable peers only for new files and commits one answer per ref", async () => {
  const {
    ctx,
    db,
    agent,
    listener,
    place,
    linked,
    link,
    prepare,
    album,
    options,
    events,
    answer,
    text,
  } = await setup();
  lineOpen.agents.set(agent.id, { ...open, files: false });
  await expect(prepareLineFiles(ctx, linked, prepare)).rejects.toMatchObject(
    unavailable,
  );
  lineOpen.agents.delete(agent.id);
  await expect(prepareLineFiles(ctx, linked, prepare)).rejects.toMatchObject(
    unavailable,
  );
  lineOpen.agents.set(agent.id, open);
  const input = await album();
  lineOpen.agents.delete(agent.id);
  await expect(sendLineFiles(ctx, linked, input)).rejects.toMatchObject(
    unavailable,
  );
  expect(events).toEqual([]);
  lineOpen.agents.set(agent.id, open);
  const sent = await sendLineFiles(ctx, linked, input);
  const request = answer(sent.id);
  lineOpen.bot = { ...open, files: false };
  await expect(answerLineFile(ctx, listener, request)).rejects.toMatchObject(
    unavailable,
  );
  lineOpen.bot = open;
  const responses = await Promise.all([
    answerLineFile(ctx, listener, request),
    answerLineFile(ctx, listener, request),
  ]);
  expect(responses[0]).toEqual({ id: expect.any(String), linked: true });
  expect(responses[1]).toEqual(responses[0]);
  lineOpen.bot = undefined;
  expect(await answerLineFile(ctx, listener, request)).toEqual(responses[0]);
  const words = await answerLineText(ctx, listener, text(sent.id));
  expect(await answerLineText(ctx, listener, text(sent.id))).toEqual(words);
  expect(events).toHaveLength(3);
  expect(JSON.stringify(events)).not.toMatch(/private|Scoped/);
  for (const viewer of [agent, linked.member]) {
    const row = await readRelayMessage(ctx, viewer.id, words.id);
    expect(row?.body).toBe("Scoped answer");
    expect(JSON.stringify(row)).not.toMatch(/_line|private/);
  }
  const page = await forMember(db, linked, placeOf(link), options);
  expect(page.messages.map(({ data }) => data)).toMatchObject([
    {
      id: responses[0].id,
      linkId: link.id,
      replyTo: { id: sent.id, ref: "9" },
      files: [{ part: "1", name: file.name, caption: "" }],
    },
    {
      id: words.id,
      linkId: link.id,
      replyTo: { id: sent.id, ref: "9" },
      text: "Scoped answer",
    },
  ]);
  const id = page.messages[0].data.files?.[0].id;
  expect(id).toBeTruthy();
  expect(
    await lineFileBytes(
      ctx,
      {
        memberId: linked.member.id,
        linkId: link.id,
        direction: "out",
        messageId: responses[0].id,
      },
      id ?? "",
    ),
  ).toEqual(file.data);
  const old = await forMember(db, linked, placeOf(link));
  expect(old.messages[0].data).not.toHaveProperty("files");
  expect(old.messages[0].data.text).not.toContain("private");
  const incoming = await forAgent(db, listener, place);
  expect(incoming.messages[0].data).not.toHaveProperty("linkId");
  expect(JSON.stringify(incoming)).not.toMatch(/private|0123456789/);
});

it("never publishes a refused answer or keeps its staged upload", async () => {
  const { ctx, db, linked, link, other, listener, answer, text, events } =
    await setup();
  const sent = await sendToAgent(ctx, linked, {
    text: "Please attach it",
    ref: "21",
  });
  const wrong = { ...listener, agent: other };
  await expect(
    answerLineFile(ctx, wrong, answer(sent.id)),
  ).rejects.toMatchObject(unknown);
  await expect(answerLineText(ctx, wrong, text(sent.id))).rejects.toMatchObject(
    unknown,
  );
  await expect(
    answerLineFile(ctx, listener, { ...answer(sent.id), linkId: randomUUID() }),
  ).rejects.toMatchObject(unknown);
  const late = { ...ctx, now: new Date(Date.now() + 25 * 3600000) };
  await expect(
    answerLineFile(late, listener, answer(sent.id)),
  ).rejects.toMatchObject({ reason: "file_expired" });
  expect(events).toHaveLength(1);
  expect(
    await db
      .select({ id: lineFile.id })
      .from(lineFile)
      .where(eq(lineFile.linkId, link.id)),
  ).toEqual([]);
  expect(
    await db
      .select()
      .from(s.relayMessage)
      .where(eq(s.relayMessage.recipientId, linked.member.id)),
  ).toEqual([]);
  expect(
    await db
      .select()
      .from(s.relayUnread)
      .where(eq(s.relayUnread.actorId, linked.member.id)),
  ).toEqual([]);
});

it("keeps expired and disabled notices safe and repeats independent of file cleanup", async () => {
  const { ctx, db, linked, member, listener, place, options, prepare, album } =
    await setup();
  await db
    .update(s.actor)
    .set({ language: "de" })
    .where(eq(s.actor.id, member.id));
  const receipt = await sendLineFiles(ctx, linked, await album());
  const disabled = await forAgent(db, listener, place, {
    ...options,
    enabled: false,
  });
  expect(disabled.messages[0].data).toMatchObject({
    files: [],
    fileError: "files_off",
    text: "Dateianhang. Falls er fehlt, frag bitte noch einmal danach.",
  });
  const late = { ...ctx, now: new Date(Date.now() + 25 * 3600000) };
  await deleteExpiredLineFiles(db, late.now);
  const page = await forAgent(db, listener, place, {
    ...options,
    now: late.now,
  });
  expect(page.messages[0].data).toMatchObject({
    files: [],
    fileError: "file_expired",
  });
  expect(
    await prepareLineFiles(late, linked, { ...prepare, parts: ["10"] }),
  ).toMatchObject({ id: receipt.id, parts: ["9", "10"] });
  expect(
    await prepareLineFiles(late, linked, {
      ...prepare,
      ref: "30",
      parts: ["30"],
      replyPart: "9",
    }),
  ).toMatchObject({ replyTo: receipt.id });
  const later = { ...ctx, now: new Date(Date.now() + 49 * 3600000) };
  expect(await prepareLineFiles(later, linked, prepare)).not.toHaveProperty(
    "id",
  );
});

it("does not project or answer a caller's imitation of a file notice", async () => {
  const {
    ctx,
    db,
    member,
    agent,
    listener,
    link,
    place,
    options,
    answer,
    text,
  } = await setup();
  const forged = await sendRelayMessage(
    { ...ctx, actor: member, via: "api" },
    {
      channel: dmChannel(member.id, agent.id),
      body: "From the app.",
      metadata: {
        via: "telegram",
        link: link.id,
        files: "1",
        parts: "42",
        ref: "42",
      },
    },
  );
  const page = await forAgent(db, listener, place, options);
  expect(page.messages[0].data.from).toBe("zack");
  expect(page.messages[0].data).not.toHaveProperty("files");
  expect(page.messages[0].data).not.toHaveProperty("linkId");
  await expect(
    answerLineFile(ctx, listener, answer(forged.id)),
  ).rejects.toMatchObject(unknown);
  await expect(
    answerLineText(ctx, listener, text(forged.id)),
  ).rejects.toMatchObject(unknown);
});

it("drops old files, scoped text and stale parents across relinking, advancing past filtered rows", async () => {
  const {
    ctx,
    db,
    member,
    agent,
    listener,
    linked,
    link,
    place,
    options,
    album,
    prepare,
    answer,
    text,
  } = await setup();
  const input = await album();
  const sent = await sendLineFiles(ctx, linked, input);
  const returned = await answerLineFile(ctx, listener, answer(sent.id));
  const words = await answerLineText(ctx, listener, text(sent.id));
  await db.delete(telegramLink).where(eq(telegramLink.id, link.id));
  const [next] = await db
    .insert(telegramLink)
    .values({ ...link, id: randomUUID(), linkedAt: new Date().toISOString() })
    .returning();
  const current = { member, link: next };
  const fresh = { ...options, linkId: next.id };
  await expect(sendLineFiles(ctx, linked, input)).rejects.toMatchObject(
    unknown,
  );
  await expect(
    prepareLineFiles(ctx, current, {
      ...prepare,
      linkId: next.id,
      replyTo: returned.id,
    }),
  ).rejects.toMatchObject(unknown);
  await expect(
    answerLineFile(ctx, listener, answer(sent.id)),
  ).rejects.toMatchObject(unknown);
  await expect(
    answerLineText(ctx, listener, { ...text(sent.id), linkId: next.id }),
  ).rejects.toMatchObject(unknown);
  await expect(
    sendToPerson(ctx, listener, text(sent.id)),
  ).rejects.toMatchObject(unknown);
  const incoming = await forAgent(db, listener, place, fresh);
  expect(incoming.messages).toEqual([]);
  expect(incoming.scan.id).toBe(sent.id);
  const outgoing = await forMember(db, current, placeOf(next), fresh);
  expect(outgoing.messages).toEqual([]);
  expect(outgoing.scan.id).toBe(words.id);
  expect(
    (await forMember(db, linked, placeOf(link), options)).messages,
  ).toEqual([]);
  // The old turn would mark this listener away if it still counted.
  await db
    .update(lineAgent)
    .set({ placeAt: new Date(Date.now() - 120000).toISOString() })
    .where(eq(lineAgent.agentId, agent.id));
  await db
    .update(s.relayMessage)
    .set({ createdAt: new Date(Date.now() - 60000).toISOString() })
    .where(eq(s.relayMessage.id, sent.id));
  expect(
    await prepareLineFiles(ctx, current, { ...prepare, linkId: next.id }),
  ).toEqual({ agentId: agent.id });
  const dm = await sendRelayMessage(
    { ...ctx, actor: member, via: "api" },
    {
      channel: dmChannel(member.id, agent.id),
      replyToId: words.id,
      body: "A new message.",
    },
  );
  const page = await forAgent(db, listener, incoming.scan, fresh);
  expect(page.messages.map(({ data }) => data)).toMatchObject([
    { id: dm.id, replyTo: null },
  ]);
});

it("rechecks ownership before committing staged files or serving repeats", async () => {
  const {
    ctx,
    db,
    agent,
    listener,
    linked,
    place,
    options,
    album,
    prepare,
    events,
    answer,
  } = await setup();
  const input = await album();
  const other = await setup();
  await db
    .update(s.actor)
    .set({ ownerId: other.member.id })
    .where(eq(s.actor.id, agent.id));
  await expect(sendLineFiles(ctx, linked, input)).rejects.toMatchObject(
    unknown,
  );
  expect(events).toEqual([]);
  await db
    .update(s.actor)
    .set({ ownerId: linked.member.id })
    .where(eq(s.actor.id, agent.id));
  const sent = await sendLineFiles(ctx, linked, input);
  await answerLineFile(ctx, listener, answer(sent.id));
  await db
    .update(s.actor)
    .set({ ownerId: other.member.id })
    .where(eq(s.actor.id, agent.id));
  await expect(prepareLineFiles(ctx, linked, prepare)).rejects.toMatchObject(
    unknown,
  );
  await expect(
    answerLineFile(ctx, listener, answer(sent.id)),
  ).rejects.toMatchObject(unknown);
  expect((await forAgent(db, listener, place, options)).messages).toEqual([]);
});

it("binds set sizes to the parent under the link lock and keeps missing names private", async () => {
  const {
    ctx,
    db,
    agent,
    place,
    linked,
    listener,
    link,
    options,
    events,
    album,
    answer,
    text,
  } = await setup();
  const { id } = await sendLineFiles(ctx, linked, await album());
  const first = { ...answer(id), set: { n: 1, of: 3 } };
  const third = { ...first, ref: `${id}.file.3`, set: { n: 3, of: 3 } };
  const sent = await answerLineFile(ctx, listener, first);
  expect(await answerLineFile(ctx, listener, first)).toEqual(sent);
  await expect(
    answerLineFile(ctx, listener, { ...first, set: { n: 1, of: 2 } }),
  ).rejects.toMatchObject(unknown);
  await expect(answerLineFile(ctx, listener, answer(id))).rejects.toMatchObject(
    unknown,
  );
  await answerLineFile(ctx, listener, third);
  const missing = await answerLineText(ctx, listener, {
    ...text(id),
    private: true,
    text: "Missing private.pdf",
  });
  expect(JSON.stringify(events)).not.toContain("private");
  const generic = await readRelayMessage(ctx, agent.id, missing.id);
  expect(generic?.body).toBe("Open Telegram to read this reply.");
  expect(JSON.stringify(generic)).not.toContain("private");
  const page = await forMember(db, linked, placeOf(link), {
    ...options,
    events: true,
  });
  expect(page.messages.map((m) => m.data)).toMatchObject([
    { set: first.set },
    { set: third.set },
    { text: "Missing private.pdf" },
  ]);
  for (const { data } of page.messages)
    expect(data.chat).toEqual({ kind: "private", id: link.chatId });
  const old = await forMember(db, linked, placeOf(link), options);
  expect(old.messages[0].data).not.toHaveProperty("set");
  expect(old.messages[1].data.files).toHaveLength(1);
  expect(
    JSON.stringify(await forMember(db, linked, placeOf(link))),
  ).not.toContain("private.pdf");
  await sendToAgent(ctx, linked, {
    ref: "25",
    text: "Try again",
    replyTo: missing.id,
  });
  const quoted = await forAgent(db, listener, place);
  expect(quoted.messages.at(-1)?.data.replyTo?.id).toBe(missing.id);
  expect(quoted.messages.at(-1)?.data.replyTo?.text).not.toContain(
    "private.pdf",
  );
  // The person's own chat gets the words it quotes, not the notice.
  const own = await forAgent(db, listener, place, {
    ...options,
    events: true,
  });
  expect(own.messages.at(-1)?.data).toMatchObject({
    chat: "private",
    replyTo: { id: missing.id, text: "Missing private.pdf" },
  });
  // Simulate the byte budget already being spent, even after file expiry.
  const [row] = await db
    .select()
    .from(s.relayMessage)
    .where(eq(s.relayMessage.id, sent.id));
  const payload = JSON.parse(row.metadata._line);
  await db
    .update(s.relayMessage)
    .set({
      metadata: {
        ...row.metadata,
        _line: JSON.stringify({ ...payload, size: 200 * 1024 * 1024 }),
      },
    })
    .where(eq(s.relayMessage.id, sent.id));
  await expect(
    answerLineFile(ctx, listener, {
      ...first,
      ref: `${id}.file.2`,
      set: { n: 2, of: 3 },
    }),
  ).rejects.toMatchObject({ reason: "file_size" });
});
