import { createHash } from "node:crypto";
import { and, asc, eq, isNotNull, isNull, sql } from "drizzle-orm";
import { z } from "zod";
import { inPerson } from "../acl/rights.ts";
import * as s from "../db/schema.ts";
import { textDraft } from "../db/schema-ours.ts";
import { defineOp, type RunContext } from "./define.ts";
import { draftNotices } from "./draft-read.ts";
import { getMemorySettings, isDocStale } from "./memory-core.ts";
import { memoryVisibility } from "./memory-visibility.ts";

/**
 * `doc.tree`: every page the caller may see, with what a tree needs and no
 * text. `doc.list` ends at 500 pages; a tree that ends early shows subpages
 * without their parent, so this one never does.
 *
 * A screen asks again after every change. It says which list it has
 * (`known`), and gets only the pages that differ from it.
 */
const what = ["pages", "archived", "resting"] as const;

async function read(ctx: RunContext, show: (typeof what)[number]) {
  const settings = await getMemorySettings(ctx);
  const rows = await ctx.db
    .select({
      id: s.doc.id,
      slug: s.doc.slug,
      title: s.doc.title,
      kind: s.doc.kind,
      draft: s.doc.draft,
      parentId: s.doc.parentId,
      project: s.project.slug,
      sort: s.doc.sort,
      standUpdatedAt: s.doc.standUpdatedAt,
      verifiedAt: s.doc.verifiedAt,
      verifyEveryDays: s.doc.verifyEveryDays,
      staleFlaggedAt: s.doc.staleFlaggedAt,
      fadedAt: s.doc.fadedAt,
      createdAt: s.doc.createdAt,
      updatedAt: s.doc.updatedAt,
      editor: s.actor.handle,
      pinnedAt: s.docPin.createdAt,
      archivedAt: s.doc.archivedAt,
    })
    .from(s.doc)
    .leftJoin(s.project, eq(s.project.id, s.doc.projectId))
    .leftJoin(s.actor, eq(s.actor.id, s.doc.updatedBy))
    .leftJoin(
      s.docPin,
      and(eq(s.docPin.docId, s.doc.id), eq(s.docPin.actorId, ctx.actor.id)),
    )
    .where(
      and(
        memoryVisibility(ctx.actor).canSeeDoc(),
        show === "archived"
          ? isNotNull(s.doc.archivedAt)
          : isNull(s.doc.archivedAt),
        show === "pages" ? eq(s.doc.draft, false) : undefined,
        show === "pages" ? isNull(s.doc.fadedAt) : undefined,
      ),
    )
    .orderBy(asc(s.doc.sort), asc(s.doc.title), asc(s.doc.slug));
  const notices = await draftNotices(
    ctx,
    "doc",
    rows.map((row) => row.id),
  );
  // A View-only caller can run without row policies. Check Edit explicitly
  // in the same query for every marker, even in a workspace with no hidden pages.
  const markers = new Map<string, { sharedDraft?: "first" | "changed" }>();
  if (inPerson(ctx) && (ctx.via === "ui" || ctx.app)) {
    const drafts = await ctx.db
      .select({ id: textDraft.docId, first: textDraft.firstPublication })
      .from(textDraft)
      .where(
        and(
          isNotNull(textDraft.docId),
          process.env.ZACK_ACL === "off"
            ? undefined
            : sql`acl.may(${ctx.actor.id}::uuid, 'doc', ${textDraft.docId}::text, 2)`,
        ),
      );
    for (const { id, first } of drafts)
      if (id) markers.set(id, { sharedDraft: first ? "first" : "changed" });
  }
  const pages = rows.map((row) => ({
    ...notices.get(row.id),
    ...markers.get(row.id),
    id: row.id,
    slug: row.slug,
    title: row.title,
    kind: row.kind,
    draft: row.draft,
    parentId: row.parentId,
    project: row.project,
    sort: row.sort,
    updatedAt: row.updatedAt,
    editor: row.editor,
    pinnedAt: row.pinnedAt,
    archivedAt: row.archivedAt,
    stale: isDocStale(row, settings, ctx.now),
    faded: Boolean(row.fadedAt),
  }));
  return show === "resting"
    ? pages.filter((page) => page.draft || page.stale || page.faded)
    : pages;
}

const digest = (text: string) =>
  createHash("sha1").update(text).digest("base64url");

/**
 * The last lists handed out, as one digest per page: enough to tell what
 * changed since. A list that is no longer here is sent whole again.
 */
const handedOut = new Map<string, Map<string, string>>();
const kept = 60;

const docTree = defineOp({
  name: "doc.tree",
  mcp: "code-only",
  summary:
    "All wiki pages without their text, however many there are, in tree order; with known only what changed since.",
  kind: "read",
  input: z.strictObject({
    show: z
      .enum(what)
      .default("pages")
      .describe("archived; resting: drafts, faded and stale pages."),
    known: z
      .string()
      .max(40)
      .optional()
      .describe("stamp of the list you have."),
  }),
  async handler(ctx, { show, known }) {
    const pages = await read(ctx, show);
    const now = new Map(
      pages.map((page) => [page.id, digest(JSON.stringify(page))]),
    );
    const stamp = digest([...now.values()].join());
    const key = (of: string) => `${ctx.actor.id} ${show} ${of}`;
    const before = known ? handedOut.get(key(known)) : undefined;
    // Again as the newest one, so the oldest goes first.
    handedOut.delete(key(stamp));
    handedOut.set(key(stamp), now);
    for (const old of handedOut.keys()) {
      if (handedOut.size <= kept) break;
      handedOut.delete(old);
    }
    const changed = pages.flatMap((page, index) =>
      before?.get(page.id) === now.get(page.id)
        ? []
        : [{ ...page, after: pages[index - 1]?.id ?? null }],
    );
    if (!before || changed.length > pages.length / 2)
      return { stamp, pages, changed: null, gone: null };
    return {
      stamp,
      pages: null,
      /** In list order; `after` is the page before it in the new list. */
      changed,
      gone: [...before.keys()].filter((id) => !now.has(id)),
    };
  },
});

export const allPagesOps = [docTree] as const;
