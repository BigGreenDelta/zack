import { sql } from "drizzle-orm";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  type CreateParams,
  FakeAiProvider,
  registerAiProvider,
  textReply,
} from "../src/ai/provider.ts";
import { createTestDb } from "../src/db/testing.ts";
import { type Actor, callOp, provisionActor, schema } from "../src/index.ts";
import { testModels } from "./ai-models.ts";

/**
 * The nightly wiki check through the AI module, with a fake provider: what a
 * model may answer, when a page is due again, how many calls run at once and
 * the language of what is written. Demo data only.
 */

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
const jobs: Promise<void>[] = [];
const start = Date.parse("2026-03-02T20:00:00Z");
const ctx = (day: number) => ({
  db: database.db,
  actor: owner,
  via: "ui" as const,
  now: new Date(start + day * 86_400_000),
  background: (job: Promise<void>) => {
    jobs.push(job);
  },
});
const settle = async () => {
  while (jobs.length) await jobs.shift();
};
type Answer = Record<string, unknown>;
const supported: Answer = {
  verdict: "supported",
  passage: null,
  replacement: null,
  ref: null,
  quote: null,
  reason: "Fine.",
  unsupported: null,
};
const isMerge = (params: CreateParams) =>
  JSON.stringify(params.system).includes("Two pages of a team wiki");
const asked = (params: CreateParams) => String(params.messages[0].content);
/** Answers the merge job and the source check; returns the calls. */
const model = (
  answers: {
    merge?: Answer;
    check?: (sent: string) => Answer | Promise<Answer>;
  } = {},
) => {
  const provider = new FakeAiProvider(testModels, async (params) =>
    textReply(
      JSON.stringify(
        isMerge(params)
          ? answers.merge
          : ((await answers.check?.(asked(params))) ?? supported),
      ),
      params.model,
    ),
  );
  registerAiProvider(() => provider);
  return provider.calls;
};
const night = async (day: number) => {
  const run = await callOp(ctx(day), "doc.upkeep", {});
  await settle();
  return run;
};
const page = (slug: string, title: string, standMd: string, day = 0) =>
  callOp(ctx(day), "doc.create", { slug, title, kind: "entity", standMd });
const remember = async (
  day: number,
  doc: string,
  text: string,
  more: { source?: string; sourceRef?: string } = {},
) => {
  await callOp(ctx(day), "doc.remember", {
    doc,
    text,
    source: "Workshop log",
    ...more,
  });
  // The database clock writes created_at; the invented dates are in `at`.
  await database.db.execute(sql`update doc_entry set created_at = at`);
};

beforeEach(async () => {
  database = await createTestDb();
  const [person] = await database.db
    .insert(schema.user)
    .values({ id: "check-owner", name: "Toni", email: "toni@check.test" })
    .returning();
  owner = await provisionActor(database.db, person);
  await callOp(ctx(0), "language.set", { language: "en", workspace: true });
}, 30_000);
afterEach(async () => {
  registerAiProvider(undefined);
  vi.unstubAllEnvs();
  await settle();
  await database.close();
});

describe("two pages with similar titles", () => {
  const twoKilns = async () => {
    await page("kiln-hall-one", "Kiln in hall 1", "Electric, 1200 degrees.");
    await page("kiln-hall-two", "Kiln in hall 2", "Gas, bought in 2019.");
  };
  const suggestions = () => database.db.select().from(schema.docSuggestion);

  it("get no suggestion when the model says they are different things", async () => {
    await twoKilns();
    const calls = model({
      merge: { standMd: null, reason: "Two different kilns." },
    });
    await night(1);
    expect(calls.filter(isMerge)).toHaveLength(1);
    expect(await suggestions()).toEqual([]);
    expect(await database.db.select().from(schema.task)).toEqual([]);

    // The answer holds until one of the pages changes.
    await night(2);
    expect(calls.filter(isMerge)).toHaveLength(1);
    await callOp(ctx(3), "doc.update", {
      slug: "kiln-hall-two",
      standMd: "Electric, 1200 degrees, stands in hall 1.",
    });
    await night(3.1);
    expect(calls.filter(isMerge)).toHaveLength(2);
  });

  it("still get one when it writes a common text", async () => {
    await twoKilns();
    model({ merge: { standMd: "One kiln.", reason: "The same kiln." } });
    await night(1);
    expect(await suggestions()).toMatchObject([
      { standMd: "One kiln.", reason: "The same kiln." },
    ]);
  });
});

it("checks a page again after a new history entry, once", async () => {
  await page("market-stall", "Market stall", "Open on Thursday.");
  await remember(0, "market-stall", "Open on Thursday.");
  const calls = model();
  await night(1);
  expect(calls).toHaveLength(1);
  await night(2);
  expect(calls).toHaveLength(1);
  await remember(3, "market-stall", "Moved to Tuesday.");
  await night(4);
  expect(calls).toHaveLength(2);
  await night(5);
  expect(calls).toHaveLength(2);
});

describe("calls at the same time", () => {
  const peak = async () => {
    for (const [slug, title] of [
      ["glaze", "Glaze recipes"],
      ["van", "Delivery van"],
      ["fair", "Spring fair"],
      ["clay", "Clay supplier"],
    ]) {
      await page(slug, title, "In use.");
      await remember(0, slug, "In use.");
    }
    let running = 0;
    let most = 0;
    const calls = model({
      check: async () => {
        most = Math.max(most, ++running);
        await new Promise((resolve) => setTimeout(resolve, 100));
        running--;
        // One failed answer must not keep its place.
        if (calls.length === 1) throw new Error("down");
        return supported;
      },
    });
    const run = await night(1);
    expect(run.factCheck?.queued).toBe(4);
    expect(calls).toHaveLength(4);
    return most;
  };

  it("are all sent at once by default", async () => {
    expect(await peak()).toBe(4);
  });
  it("stay within ZACK_AI_UPKEEP_PARALLEL", async () => {
    vi.stubEnv("ZACK_AI_UPKEEP_PARALLEL", "1");
    expect(await peak()).toBe(1);
  });
  it("ignore a value that is no whole number above zero", async () => {
    vi.stubEnv("ZACK_AI_UPKEEP_PARALLEL", "0");
    expect(await peak()).toBe(4);
  });
});

it("writes a correction in the language of the workspace", async () => {
  const task = await callOp(ctx(0), "task.create", {
    title: "Book the fair",
    status: "todo",
  });
  const comment = await callOp(ctx(0), "comment.add", {
    id: task.num,
    text: "We get booth C07.",
  });
  await page("fair-notes", "Notes", "Other page.");
  await remember(0, "fair-notes", "Fair confirmed.", { source: "Letter" });
  const [entry] = await database.db.select().from(schema.docEntry);
  await page("spring-fair", "Spring fair", "Booth B14.");
  await remember(0, "spring-fair", "Booth assigned.", {
    sourceRef: `comment:${comment.id}`,
  });
  await remember(0, "spring-fair", "Fair confirmed.", {
    sourceRef: `entry:${entry.id}`,
  });
  let sent = "";
  model({
    check: (data) => {
      if (!data.includes('"slug":"spring-fair"')) return supported;
      sent = data;
      return {
        verdict: "corrected",
        passage: "Booth B14.",
        replacement: "Booth C07.",
        ref: `comment:${comment.id}`,
        quote: "We get booth C07.",
        reason: "The booth changed.",
        unsupported: null,
      };
    },
  });
  await night(1);
  const [suggestion] = await database.db.select().from(schema.docSuggestion);
  expect(suggestion.reason).toBe(
    `According to Comment on Z-${task.num}: “We get booth C07.”`,
  );
  expect(suggestion.correction?.label).toBe(`Comment on Z-${task.num}`);
  await callOp(ctx(1), "project.create", {
    name: "Fair",
    slug: "fair",
    prefix: "FAIR",
  });
  await callOp(ctx(1), "task.update", { id: task.num, project: "fair" });
  const current = await callOp(ctx(1), "doc.get", { slug: "spring-fair" });
  expect(current.suggestions[0].reason).toContain("Comment on FAIR-1");
  const preview = await callOp(ctx(1), "suggestion.preview", {
    doc: "spring-fair",
  });
  expect(preview.suggestions[0].reason).toContain("Comment on FAIR-1");
  await night(2);
  const inbox = await callOp(ctx(2), "inbox.list", {});
  expect(
    inbox
      .flatMap((row) => row.digestLines ?? [])
      .some(
        (line) =>
          line.correction?.label === "Comment on FAIR-1" &&
          line.label.includes("FAIR-1"),
      ),
  ).toBe(true);
  expect(sent).toContain('"label":"Letter (in “fair-notes”)"');
  const events = await database.db
    .select({ summary: schema.event.summary })
    .from(schema.event);
  expect(events.map((event) => event.summary)).toContain(
    "Set up the AI author.",
  );
});
