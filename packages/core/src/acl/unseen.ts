import { inArray, or } from "drizzle-orm";
import * as s from "../db/schema.ts";
import type { RunContext } from "../ops/define.ts";
import { asServer } from "./identity.ts";

/**
 * Before a project, asset or idea goes for good: the connections and wins that
 * name it and that the caller may not see, because they also hang on something
 * hidden from them. The caller's own deletion did the visible ones already.
 * They go the same way: to the target, or the connection goes and the win lets
 * go. Left behind, they would be open to whoever sees their other end.
 *
 * The history has them as an entry of their own, hidden from this caller, whose
 * undo does not bring them back: the workspace owner can undo that entry.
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
    const audit = ctx.audit.sibling();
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
      await audit.update("win", win, { of: target ?? null });
    await audit.flush("Moved what else named a deleted record.");
  });
}
