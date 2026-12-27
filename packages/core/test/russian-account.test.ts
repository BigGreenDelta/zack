import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { aiProblemText, translateAiProblem } from "../src/ai/problem.ts";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type InvitationMail,
  languageOfActor,
  languageOfEmail,
  provisionActor,
  schema,
  workspaceLanguage,
} from "../src/index.ts";
import { translateGoogleProblem } from "../src/meetings/google-problem.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let member: Actor;
const sent: InvitationMail[] = [];
const jobs: Promise<void>[] = [];
const context = (actor: Actor) => ({
  db: database.db,
  actor,
  via: "api" as const,
  now: new Date("2026-12-27T12:00:00Z"),
  mailer: { invitation: async (mail: InvitationMail) => void sent.push(mail) },
  background: (job: Promise<void>) => void jobs.push(job),
});

beforeAll(async () => {
  database = await createTestDb();
  const accounts = await database.db
    .insert(schema.user)
    .values([
      { id: "owner", name: "Workspace Owner", email: "owner@example.test" },
      { id: "toni", name: "Toni Hartwig", email: "toni@example.test" },
    ])
    .returning();
  owner = await provisionActor(database.db, accounts[0]);
  member = await provisionActor(database.db, accounts[1]);
}, 30_000);
afterAll(async () => database?.close());

it("keeps Russian as a person's own language", async () => {
  expect(
    await callOp(context(member), "language.set", { language: "ru" }),
  ).toMatchObject({ own: "ru", resolved: "ru" });
  const people = await database.db.select().from(schema.actor);
  const person = people.find(({ id }) => id === member.id) as Actor;
  expect(await callOp(context(person), "me", {})).toMatchObject({
    language: "ru",
  });
  expect(await languageOfActor(database.db, person)).toBe("ru");
  expect(await languageOfEmail(database.db, "toni@example.test")).toBe("ru");
  expect(await workspaceLanguage(database.db)).toBe("en");
});

it("keeps Russian as the workspace default, for people who chose nothing", async () => {
  await callOp(context(owner), "language.set", {
    language: "ru",
    workspace: true,
  });
  expect(await workspaceLanguage(database.db)).toBe("ru");
  expect(await callOp(context(owner), "language.get", {})).toMatchObject({
    own: null,
    workspace: "ru",
    resolved: "ru",
    available: ["en", "de", "ru"],
  });
});

it("tells the speech provider the language of whoever recorded it", async () => {
  const heard: unknown[] = [];
  const transcriber = {
    async transcribe(_audio: unknown, language?: string) {
      heard.push(language);
      return "Проверить смету.";
    },
  };
  await database.db
    .update(schema.actor)
    .set({ language: "de" })
    .where(eq(schema.actor.id, owner.id));
  const people = await database.db.select().from(schema.actor);
  for (const id of [member.id, owner.id]) {
    const actor = people.find((each) => each.id === id) as Actor;
    for (const op of ["source.transcribe", "source.voice"] as const) {
      const data = Buffer.from([1, 2, 3]);
      const [file] = await database.db
        .insert(schema.file)
        .values({
          name: "memo.webm",
          mime: "audio/webm",
          size: data.length,
          data,
          createdBy: id,
        })
        .returning();
      await callOp({ ...context(actor), transcriber }, op, {
        fileId: file.id,
      });
      await Promise.all(jobs.splice(0));
    }
  }
  expect(heard).toEqual(["ru", "ru", "de", "de"]);
  await database.db
    .update(schema.actor)
    .set({ language: null })
    .where(eq(schema.actor.id, owner.id));
});

it("invites in Russian, by the workspace or by choice", async () => {
  await callOp(context(owner), "invite.create", {
    email: "one@example.test",
  });
  await Promise.all(jobs.splice(0));
  expect(sent.at(-1)).toMatchObject({ language: "ru" });
  await callOp(context(owner), "invite.create", {
    email: "two@example.test",
    language: "de",
  });
  await callOp(context(owner), "invite.resend", {
    email: "two@example.test",
    language: "ru",
  });
  await Promise.all(jobs.splice(0));
  expect(sent.at(-1)).toMatchObject({ language: "ru" });
});

it("words a stored problem for its reader, whatever language it was stored in", () => {
  for (const stored of ["en", "de", "ru"] as const)
    for (const reader of ["en", "de", "ru"] as const)
      expect(translateAiProblem(aiProblemText("outage", stored), reader)).toBe(
        aiProblemText("outage", reader),
      );
  const german = "Google antwortet mit Fehler 503. Zack versucht es weiter.";
  const english = "Google responded with error 503. Zack will keep trying.";
  expect(translateGoogleProblem(german, "en")).toBe(english);
  expect(translateGoogleProblem(english, "de")).toBe(german);
  expect(translateGoogleProblem(german, "ru")).not.toBe(german);
  expect(translateGoogleProblem("Something else 503", "ru")).toBe(
    "Something else 503",
  );
});
