import type { Db } from "../../src/db/index.ts";
import { type Actor, callOp, schema as s } from "../../src/index.ts";
import { type Case, pages } from "./pages.ts";

/** Stores the invented pages, each a week older than the one before. */
export async function storePages(db: Db, by: string) {
  const at = (index: number) =>
    new Date(Date.UTC(2026, 9, 1) - index * 7 * 864e5).toISOString();
  const rows = await db
    .insert(s.doc)
    .values(
      pages.map(({ slug, title, stand, body, aliases }, index) => ({
        slug,
        title,
        standMd: stand,
        bodyMd: body,
        aliases,
        createdBy: by,
        updatedBy: by,
        updatedAt: at(index),
      })),
    )
    .returning({ id: s.doc.id, slug: s.doc.slug });
  const id = new Map(rows.map((row) => [row.slug, row.id]));
  await db.insert(s.docEntry).values(
    pages.flatMap(({ slug, facts = [] }, index) =>
      facts.map((text) => ({
        docId: id.get(slug) as string,
        at: at(index),
        text,
        source: "Kitchen table",
        actorId: by,
      })),
    ),
  );
}

/** At which place the right page stands in the list of pages; 0 is nowhere. */
export async function placeOf(
  db: Db,
  actor: Actor,
  query: string,
  page: string,
) {
  const { docs, passages } = await callOp(
    { db, actor, via: "ui", now: new Date(Date.UTC(2026, 9, 2)) },
    "search",
    { query },
  );
  return {
    pages: docs.map(({ slug }) => slug),
    place: docs.findIndex(({ slug }) => slug === page) + 1,
    passage: passages.findIndex(({ open }) => open === `doc.get ${page}`) + 1,
  };
}

/** The share of cases with the right page among the first three. */
export const share = (places: { place: number }[]) =>
  places.filter(({ place }) => place > 0 && place <= 3).length / places.length;

export const groups = (cases: Case[]) =>
  (["en", "ru", "de"] as const).flatMap((language) =>
    [false, true].map((aside) => ({
      language,
      aside,
      cases: cases.filter(
        (one) => one.language === language && !!one.aside === aside,
      ),
    })),
  );
