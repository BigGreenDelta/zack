import { inArray, or, sql } from "drizzle-orm";
import { resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import type { RunContext } from "../ops/define.ts";
import { asServer } from "./identity.ts";

/**
 * Before a project, asset or idea goes for good: the connections and wins that
 * name it and that the caller may not see, because they also hang on something
 * hidden from them. The caller's own deletion did the visible ones already.
 * They go to the target too. Without one they are removed, the wins as well:
 * left behind, they would be open to whoever sees their other end.
 *
 * The history has them as an entry of their own, hidden from this caller, whose
 * undo does not bring them back: the workspace owner can undo that entry. An
 * area that is switched off does not stop them: the refusal would tell of them.
 */
export function releaseUnseen(
  ctx: Pick<RunContext, "db" | "audit">,
  refs: string[],
  target?: string,
) {
  return asServer(ctx.db, async () => {
    const at = (places: string[]) =>
      ctx.db.query.portfolioLink.findMany({
        where: or(
          inArray(s.portfolioLink.from, places),
          inArray(s.portfolioLink.to, places),
        ),
      });
    const links = await at(refs);
    const wins = await ctx.db.query.win.findMany({
      where: inArray(s.win.of, refs),
    });
    if (!links.length && !wins.length) return;
    const audit = ctx.audit.sibling(true);
    const key = (row: { from: string; to: string; label: string }) =>
      JSON.stringify([row.from, row.to, row.label]);
    const taken = new Set((target ? await at([target]) : []).map(key));
    const follow = (ref: string) =>
      target && refs.includes(ref) ? target : ref;
    for (const link of links) {
      const moved = { from: follow(link.from), to: follow(link.to) };
      const place = key({ ...link, ...moved });
      if (!target || moved.from === moved.to || taken.has(place))
        await audit.remove("portfolio_link", link);
      else await audit.update("portfolio_link", link, moved);
      taken.add(place);
    }
    for (const win of wins)
      if (target) await audit.update("win", win, { of: target });
      else await audit.remove("win", win);
    await audit.flush("Moved what else named a deleted record.");
  });
}

/**
 * The same for the wins that have it as their contact or source: the database
 * would refuse the deletion, and tell of them. They let go of it, or are
 * removed where somebody could read them only then.
 */
export function detachUnseen(
  ctx: Pick<RunContext, "db" | "audit">,
  field: "contactId" | "sourceId",
  ids: string[],
) {
  return asServer(ctx.db, async () => {
    const wins = await ctx.db.query.win.findMany({
      where: inArray(s.win[field], ids),
    });
    if (!wins.length) return;
    const audit = ctx.audit.sibling(true);
    // Who can read which of them. Other agents see what their person sees.
    const readers = async () =>
      resultRows<{ win: string; who: string }>(
        await ctx.db.execute(sql`select w.id as win, a.id as who from win w cross join actor a
          where w.id in ${wins.map(({ id }) => id)} and (a.kind = 'human' or acl.own_set(a.id))
            and acl.may(a.id, 'win', w.id::text, 1)`),
      );
    const key = (row: { win: string; who: string }) => `${row.win} ${row.who}`;
    const before = new Set((await readers()).map(key));
    const free = ctx.db.update(s.win).set({ [field]: null });
    await free.where(inArray(s.win[field], ids));
    const opened = new Set(
      (await readers())
        .filter((row) => !before.has(key(row)))
        .map(({ win }) => win),
    );
    for (const win of wins)
      if (opened.has(win.id)) await audit.remove("win", win);
      else await audit.update("win", win, { [field]: null });
    await audit.flush("Moved what else named a deleted record.");
  });
}
