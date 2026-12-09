import { randomBytes } from "node:crypto";
import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { type Call, runKey } from "../../cli/src/keys.ts";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  provisionActor,
  schema,
} from "../src/index.ts";

/**
 * One collection per project: every project keeps its own DATABASE_URL,
 * and running a project gets exactly its own environment. All values are
 * made up.
 */
let database: Awaited<ReturnType<typeof createTestDb>>;
let lead: Actor, dev: Actor, bot: Actor;
let now = new Date();
const jobs: Promise<void>[] = [];
function client(actor: Actor): Call {
  const ctx = (): OpContext => ({
    db: database.db,
    actor,
    via: "api",
    now,
    background: (job) => jobs.push(job),
  });
  return (name, input) => callOp(ctx(), name, input);
}
beforeAll(async () => {
  database = await createTestDb();
  vi.stubEnv("ZACK_REQUEST_SECRET_KEY", randomBytes(32).toString("base64"));
  const users = await database.db
    .insert(schema.user)
    .values(
      ["lead", "dev"].map((id) => ({
        id,
        name: id,
        email: `${id}@example.test`,
      })),
    )
    .returning();
  lead = await provisionActor(database.db, users[0]);
  dev = await provisionActor(database.db, users[1]);
  await enableTestAreas(database.db);
  await client(dev)("agent.create", { handle: "dev-bot" });
  [bot] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "dev-bot"));
}, 30000);
afterAll(async () => {
  await Promise.all(jobs);
  await database?.close();
  vi.unstubAllEnvs();
});

const values = {
  praxis: {
    DATABASE_URL: "demo-praxis-db",
    STRIPE_SECRET_KEY: "demo-praxis-pay",
  },
  kanzlei: {
    DATABASE_URL: "demo-kanzlei-db",
    RESEND_API_KEY: "demo-kanzlei-mail",
  },
};
/** A program that prints its environment's two names, for runKey. */
const printEnv = (names: string[]) => [
  process.execPath,
  "-e",
  `process.exit(${JSON.stringify(names)}.map(n => process.env[n] ?? "-").join(",") === process.argv[1] ? 0 : 1)`,
];
async function cards(batch: string) {
  return (await database.db.select().from(schema.request)).filter(
    (r) => r.approval?.review?.batch === batch,
  );
}

it("keeps the same name apart in two collections, by request, grant and run", async () => {
  const d = client(dev),
    b = client(bot);
  // Two projects of one person, both with DATABASE_URL; aliases repeat too.
  await d("key.create", {
    bundle: "praxis",
    purpose: "Praxis-Projekt",
    variables: Object.keys(values.praxis),
    aliases: { db: "DATABASE_URL" },
  });
  await d("key.create", {
    bundle: "kanzlei",
    purpose: "Kanzlei-Projekt",
    variables: Object.keys(values.kanzlei),
    aliases: { db: "DATABASE_URL" },
  });
  // Importing a project's .env into its collection never collides.
  for (const [bundle, entries] of Object.entries(values))
    await d("key.import", {
      bundle,
      entries: Object.entries(entries).map(([name, credential]) => ({
        name,
        credential,
      })),
    });
  // Without a collection a shared name is refused with both named.
  const both =
    "DATABASE_URL is in praxis and kanzlei. Name one: praxis/DATABASE_URL or kanzlei/DATABASE_URL.";
  await expect(
    d("key.set", { name: "DATABASE_URL", credential: "demo-where" }),
  ).rejects.toThrow(both);
  await expect(d("key.versions", { name: "DATABASE_URL" })).rejects.toThrow(
    both,
  );
  for (const name of ["DATABASE_URL", "db"])
    await expect(
      b("key.request", { name, reason: "Projekt starten", minutes: 5 }),
    ).rejects.toThrow(`${name} is in praxis and kanzlei.`);
  // Each collection has its own value.
  for (const [bundle, entries] of Object.entries(values))
    expect(
      (
        await d("key.reveal", {
          name: `${bundle}/DATABASE_URL`,
          intent: "reveal",
        })
      ).value,
    ).toBe(entries.DATABASE_URL);
  expect((await d("key.get", { name: "kanzlei/db" })).ref).toBe(
    "kanzlei/DATABASE_URL",
  );

  // Ask for a whole collection: the card offers each key as collection/NAME.
  const asked = await b("key.request", {
    name: "praxis",
    reason: "Praxis lokal starten",
    minutes: 10,
  });
  const [card] = await cards(asked.id);
  expect(card.approval?.review?.keys).toEqual([
    "praxis/DATABASE_URL",
    "praxis/STRIPE_SECRET_KEY",
  ]);
  expect(card.approval?.review?.card?.items).toMatchObject([
    { bundle: "praxis", keys: ["DATABASE_URL", "STRIPE_SECRET_KEY"] },
  ]);
  await d("request.answer", { id: card.id, verdict: "yes" });
  const status = await b("key.status", { id: asked.id });
  expect(status.items).toMatchObject([
    {
      collection: "praxis",
      selected: ["praxis/DATABASE_URL", "praxis/STRIPE_SECRET_KEY"],
      run: ["praxis"],
    },
  ]);
  expect(status.summary).toContain(
    "Next: zack keys run praxis -- your-program.",
  );

  // Run the project with its environment: every value under its real name.
  expect(
    await runKey(
      b,
      ["praxis"],
      [
        ...printEnv(["DATABASE_URL", "STRIPE_SECRET_KEY", "RESEND_API_KEY"]),
        "demo-praxis-db,demo-praxis-pay,-",
      ],
    ),
  ).toBe(0);
  // A grant for praxis never opens kanzlei, by any name.
  await expect(
    b("key.fetch", { names: ["kanzlei/DATABASE_URL"] }),
  ).rejects.toThrow("No grant for kanzlei/DATABASE_URL");
  await expect(b("key.fetch", { names: ["kanzlei"] })).rejects.toThrow(
    "No grant",
  );
  await expect(b("key.fetch", { names: ["RESEND_API_KEY"] })).rejects.toThrow(
    "No grant",
  );
  // The bare name is unique among what was granted, so it means praxis.
  expect((await b("key.fetch", { names: ["DATABASE_URL"] })).values).toEqual({
    DATABASE_URL: "demo-praxis-db",
  });

  // Now kanzlei's DATABASE_URL too: each program gets its own.
  const second = await b("key.request", {
    name: "kanzlei/DATABASE_URL",
    reason: "Kanzlei-Migration testen",
    minutes: 10,
  });
  const [kanzleiCard] = await cards(second.id);
  expect(kanzleiCard.approval?.review?.keys).toEqual(["kanzlei/DATABASE_URL"]);
  await d("request.answer", {
    id: kanzleiCard.id,
    verdict: "yes",
    approvedKeys: ["kanzlei/DATABASE_URL"],
  });
  expect(
    await runKey(
      b,
      ["kanzlei/DATABASE_URL"],
      [...printEnv(["DATABASE_URL", "STRIPE_SECRET_KEY"]), "demo-kanzlei-db,-"],
    ),
  ).toBe(0);
  expect(
    await runKey(
      b,
      ["praxis"],
      [...printEnv(["DATABASE_URL"]), "demo-praxis-db"],
    ),
  ).toBe(0);
  // Now the bare name is ambiguous, and one run never mixes two projects.
  await expect(b("key.fetch", { names: ["DATABASE_URL"] })).rejects.toThrow(
    "DATABASE_URL is granted in kanzlei and praxis. Name one: kanzlei/DATABASE_URL or praxis/DATABASE_URL.",
  );
  await expect(
    b("key.fetch", { names: ["praxis", "kanzlei/DATABASE_URL"] }),
  ).rejects.toThrow("DATABASE_URL would come from praxis and kanzlei.");

  // key.leases shows each grant with its collection.
  const leases = await d("key.leases", {});
  expect(leases.map((l) => [l.collection, l.keys]).sort()).toEqual([
    ["kanzlei", ["kanzlei/DATABASE_URL"]],
    ["praxis", ["praxis/DATABASE_URL", "praxis/STRIPE_SECRET_KEY"]],
  ]);
  // Ending a grant names what to change at the provider, with its collection.
  const praxisLease = leases.find((l) => l.collection === "praxis");
  if (!praxisLease) throw new Error("Missing praxis grant");
  expect((await d("key.end", { id: praxisLease.lease.id })).rotate).toEqual([
    "praxis/DATABASE_URL",
    "praxis/STRIPE_SECRET_KEY",
  ]);
  // kanzlei's grant is untouched by the end of praxis's.
  expect(
    (await b("key.fetch", { names: ["kanzlei/DATABASE_URL"] })).values,
  ).toEqual({ DATABASE_URL: "demo-kanzlei-db" });
  // One request for both: key.status gives one run per collection, since
  // a single process cannot hold two DATABASE_URL.
  const both2 = await b("key.request", {
    names: ["praxis", "kanzlei/DATABASE_URL"],
    reason: "Beide Projekte prüfen",
    minutes: 10,
  });
  for (const c of await cards(both2.id))
    await d("request.answer", { id: c.id, verdict: "yes" });
  const next = (await b("key.status", { id: both2.id })).summary;
  expect(next).toContain("zack keys run praxis -- your-program");
  expect(next).toContain("zack keys run kanzlei/DATABASE_URL -- your-program");
  expect(next).toContain("One run per collection: they share a name.");
  expect(next).not.toMatch(/run (praxis kanzlei|kanzlei\/DATABASE_URL praxis)/);
});

it("refuses a move onto a name the collection has, and lets a personal collection share a name", async () => {
  const d = client(dev);
  await expect(
    d("key.move", { name: "praxis/DATABASE_URL", to: "kanzlei" }),
  ).rejects.toThrow(
    "kanzlei already has DATABASE_URL; a name is unique within its collection. Erase kanzlei/DATABASE_URL first, or move it to another collection.",
  );
  // A name the target lacks moves, value and all.
  await d("key.move", {
    name: "STRIPE_SECRET_KEY",
    bundle: "praxis",
    to: "kanzlei",
  });
  expect(
    (
      await d("key.reveal", {
        name: "kanzlei/STRIPE_SECRET_KEY",
        intent: "reveal",
      })
    ).value,
  ).toBe("demo-praxis-pay");
  // A person's own collection can hold a name a shared one also has.
  await d("key.set", {
    name: "personal/DATABASE_URL",
    credential: "demo-own-db",
  });
  expect(
    (await d("key.reveal", { name: "personal/DATABASE_URL", intent: "reveal" }))
      .value,
  ).toBe("demo-own-db");
  await expect(d("key.versions", { name: "DATABASE_URL" })).rejects.toThrow(
    "DATABASE_URL is in praxis, kanzlei and personal. Name one: praxis/DATABASE_URL, kanzlei/DATABASE_URL or personal/DATABASE_URL.",
  );
  // Another person never sees that personal name, so for them it is not ambiguous.
  const l = client(lead);
  await l("key.create", {
    bundle: "lead-tools",
    purpose: "Eigene Werkzeuge",
    variables: ["TOOL_KEY"],
  });
  await l("key.set", {
    name: "personal/TOOL_KEY",
    credential: "demo-lead-own",
  });
  expect((await d("key.list", {})).map((b) => b.collection).sort()).toEqual([
    "kanzlei",
    "lead-tools",
    "personal",
    "praxis",
  ]);
});

it("still approves a card from before collections, which offered bare names", async () => {
  const d = client(dev),
    b = client(bot);
  now = new Date(+now + 3600000);
  const asked = await b("key.request", {
    name: "kanzlei/RESEND_API_KEY",
    reason: "Mailversand testen",
    minutes: 5,
  });
  const [card] = await cards(asked.id);
  // What an upgraded database holds: the review lists bare names.
  const approval = card.approval;
  if (!approval?.review) throw new Error("Missing review");
  await database.db
    .update(schema.request)
    .set({
      approval: {
        ...approval,
        review: { ...approval.review, keys: ["RESEND_API_KEY"] },
      },
    })
    .where(eq(schema.request.id, card.id));
  await d("request.answer", {
    id: card.id,
    verdict: "yes",
    approvedKeys: ["RESEND_API_KEY"],
  });
  expect((await b("key.status", { id: asked.id })).approved).toEqual([
    "kanzlei/RESEND_API_KEY",
  ]);
  expect((await b("key.fetch", { names: ["RESEND_API_KEY"] })).values).toEqual({
    RESEND_API_KEY: "demo-kanzlei-mail",
  });
});
