import { and, eq, inArray, isNull } from "drizzle-orm";
import { systemAudit } from "./ai/notice.ts";
import type { Db } from "./db/index.ts";
import * as s from "./db/schema.ts";
import { forbidden, validation } from "./errors.ts";
import { recipientLanguage } from "./language.ts";
import { wikiLinks } from "./wiki-links.ts";

/**
 * "Für Agenten": the one wiki page in which a team tells every agent how it
 * works. Each agent's manual (prime) carries its start as the team's rules
 * and lists the pages it links to. It belongs to the workspace owner, is
 * pinned for them, and is created with the workspace or, for a workspace
 * that existed before, the next time the server starts or an agent primes.
 * Its address stays fixed so every agent finds it; people edit it like any
 * page, agents do not (they would be writing rules for all other agents).
 */
export const agentPageSlug = "fuer-agenten";

/** How much of the page the manual carries. */
export const agentPageChars = 1800;

const seeds = {
  de: {
    title: "Für Agenten",
    bodyMd: `Wie wir in diesem Team mit Agenten arbeiten. Jeder Agent bekommt diese Seite zu Beginn jeder Sitzung; ändern darf sie jeder Mensch im Team.

- Kunden und Projekte heißen so wie in Zack; vor einem neuen Namen erst suchen.
- Zusagen an Kunden sind Entscheidungen: auf der Seite des Kunden mit Quelle festhalten.
- Was nur im Chat gesagt wurde, kommt in Zack, bevor die Sitzung endet.

Seiten, die Agenten bei Bedarf lesen sollen, hier verlinken.
`,
  },
  en: {
    title: "For agents",
    bodyMd: `How this team works with agents. Every agent gets this page at the start of each session; anyone in the team may change it.

- Customers and projects are called what Zack calls them; search before you add a new name.
- Promises to customers are decisions: record them on the customer's page with their source.
- What was only said in chat goes into Zack before the session ends.

Link pages here that agents should read when relevant.
`,
  },
} as const;

/**
 * Creates the page when the workspace has an owner and no page at this
 * address (archived counts as present: the team turned it off). Call it
 * inside a write transaction, which holds the workspace's write lock.
 */
export async function ensureAgentPage(db: Db, at: Date) {
  const [present] = await db
    .select({ id: s.doc.id })
    .from(s.doc)
    .where(eq(s.doc.slug, agentPageSlug));
  if (present) return;
  const [owner] = await db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(
      and(
        eq(s.actor.kind, "human"),
        eq(s.actor.role, "owner"),
        isNull(s.actor.disabledAt),
        isNull(s.actor.removedAt),
      ),
    )
    .orderBy(s.actor.createdAt)
    .limit(1);
  if (!owner) return;
  const seed = seeds[await recipientLanguage(db)];
  const audit = systemAudit(db, at, "doc.create");
  const stamp = at.toISOString();
  const doc = await audit.insert("doc", {
    slug: agentPageSlug,
    title: seed.title,
    bodyMd: seed.bodyMd,
    createdBy: owner.id,
    updatedBy: owner.id,
    updatedAt: stamp,
  });
  await audit.insert("doc_version", {
    docId: doc.id,
    title: doc.title,
    bodyMd: doc.bodyMd,
    actorId: owner.id,
    at: stamp,
  });
  await audit.insert("doc_pin", { docId: doc.id, actorId: owner.id });
  await audit.flush(`Created ${seed.title}`, undefined, {
    entity: "doc",
    id: doc.id,
  });
}

export type AgentPage = {
  title: string;
  slug: string;
  /** The page's first `agentPageChars` characters, cut at a line end. */
  text: string;
  /** More text follows on the page. */
  more: boolean;
  updatedAt: string;
  updatedBy: string;
  /** Pages it links to that exist, in link order. */
  links: { title: string; slug: string }[];
};

/** The page as the manual shows it, or null when there is none or it is archived. */
export async function readAgentPage(
  db: Db,
  origin?: string,
): Promise<AgentPage | null> {
  const [page] = await db
    .select({
      title: s.doc.title,
      slug: s.doc.slug,
      bodyMd: s.doc.bodyMd,
      updatedAt: s.doc.updatedAt,
      archivedAt: s.doc.archivedAt,
      updatedBy: s.actor.handle,
    })
    .from(s.doc)
    .innerJoin(s.actor, eq(s.actor.id, s.doc.updatedBy))
    .where(eq(s.doc.slug, agentPageSlug));
  if (!page || page.archivedAt) return null;
  const body = page.bodyMd.trim();
  let text = body.slice(0, agentPageChars);
  if (text.length < body.length) {
    const end = text.lastIndexOf("\n");
    if (end > agentPageChars / 2) text = text.slice(0, end);
  }
  const slugs = [...wikiLinks(page.bodyMd, origin)].filter(
    (slug) => slug !== agentPageSlug,
  );
  const linked = slugs.length
    ? await db
        .select({ title: s.doc.title, slug: s.doc.slug })
        .from(s.doc)
        .where(and(inArray(s.doc.slug, slugs), isNull(s.doc.archivedAt)))
    : [];
  return {
    title: page.title,
    slug: page.slug,
    text: text.trimEnd(),
    more: text.length < body.length,
    updatedAt: page.updatedAt,
    updatedBy: page.updatedBy,
    links: slugs.flatMap((slug) => linked.filter((doc) => doc.slug === slug)),
  };
}

/**
 * Agents read the team's rules; people write them. Any change to the page
 * by an agent is refused, and nobody moves it off its address.
 */
export function guardAgentPage(
  actor: { kind: string },
  doc: { slug: string },
  change: { slug?: string } = {},
) {
  if (doc.slug !== agentPageSlug) return;
  if (actor.kind === "agent")
    forbidden(
      "Only people edit the team's rules for agents (fuer-agenten).",
      "Tell your person what you would change and why; they edit the page.",
    );
  if (change.slug !== undefined && change.slug !== agentPageSlug)
    validation(
      "This page keeps its address: every agent reads it as fuer-agenten.",
      "Change its title or text instead.",
    );
}
