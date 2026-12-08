import { inArray } from "drizzle-orm";
import { actor, type keyBundle, type keyLease } from "../db/schema.ts";
import type { RunContext } from "./define.ts";
import { notifyOwner } from "./requests.ts";

/**
 * A grant whose values were fetched has ended (it expired, was ended, its
 * access was withdrawn, or the request was withdrawn). Both people who let
 * it happen learn what was fetched: the bundle's owner, who rotates the
 * values at the provider, and the person who approved their agent's use.
 * `skip` is whoever ended it just now and already holds the list.
 *
 * The note is a record under Notiert (inbox-cards.ts reads `action.rotate`):
 * nothing waits on it.
 */
export async function rotationReminder(
  ctx: RunContext,
  bundle: typeof keyBundle.$inferSelect,
  lease: typeof keyLease.$inferSelect,
  skip?: string,
) {
  const names = lease.fetched;
  if (!names.length) return;
  const ids = [...new Set([bundle.ownerId, lease.requesterId, lease.personId])];
  const people = await ctx.db
    .select()
    .from(actor)
    .where(inArray(actor.id, ids));
  const by = (id: string) => people.find((p) => p.id === id);
  const requester = by(lease.requesterId);
  const person = by(lease.personId);
  const owner = by(bundle.ownerId);
  const list = names.join(", ");
  const recipients = [bundle.ownerId, lease.personId].filter(
    (id, i, all) =>
      all.indexOf(id) === i &&
      id !== skip &&
      // A person who fetched for themselves already knows.
      id !== lease.requesterId &&
      by(id)?.kind === "human",
  );
  for (const recipient of recipients) {
    const forOwner = recipient === bundle.ownerId;
    const who =
      requester?.kind !== "agent"
        ? (requester?.name ?? "jemandem")
        : !forOwner
          ? `deines Agenten @${requester.handle}`
          : `@${requester.handle} (Agent von ${person?.name ?? "jemandem"})`;
    const reminder = await ctx.audit.insert("request", {
      ownerId: recipient,
      requesterId: recipient,
      action: { where: bundle.rotationUrl ?? bundle.name, rotate: names },
      question: {
        question: `Zugriff ${requester?.kind === "agent" && !forOwner ? who : `von ${who}`} auf ${list} beendet`,
        activity: forOwner
          ? `Beim Anbieter wechseln: ${list}.`
          : `Abgerufen: ${list}. Die Werte wechselt ${owner?.name ?? "die Person, der die Sammlung gehört"} beim Anbieter.`,
        blocker: "",
        options: [],
        recommended: "",
        reason: forOwner
          ? "Diese Werte wurden abgerufen und funktionieren weiter, bis du sie beim Anbieter änderst."
          : "Du hast diese Nutzung freigegeben. Hier steht, was damit abgerufen wurde.",
        fallback: "Die Namen stehen im Verlauf.",
      },
      deadline: new Date(+ctx.now + 7 * 86400000).toISOString(),
    });
    await notifyOwner(ctx, reminder);
  }
}
