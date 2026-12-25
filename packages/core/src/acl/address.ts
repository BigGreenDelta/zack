import { sql } from "drizzle-orm";
import { type Db, resultRows } from "../db/index.ts";
import { OpError } from "../errors.ts";
import type { OpContext } from "../ops/define.ts";
import { hidesFrom } from "./recipients.ts";

/**
 * Renaming to an address that is taken. The author's refusals name the holder,
 * so one that names nobody would tell of a hidden record. Someone from whom a
 * project is hidden reads the same sentence for every taken address. (A new
 * record gets the next free one, see `addresses` in install.ts.)
 */
export async function addressTaken(
  ctx: Pick<OpContext, "actor"> & { db: Db },
  error: unknown,
  name: string,
  input: unknown,
) {
  const table = /^(project|doc)\./.exec(name)?.[1];
  const { newSlug: slug, slug: current } = (input ?? {}) as Record<
    string,
    unknown
  >;
  if (!table || typeof slug !== "string" || slug === current) return;
  const { code } = ((error as Error | null)?.cause ?? error ?? {}) as {
    code?: string;
  };
  if (code !== "23505" && code !== "conflict") return;
  if (!(await hidesFrom(ctx.db, ctx.actor.id))) return;
  const [row] = resultRows<{ taken: boolean }>(
    await ctx.db.execute(
      sql`select exists (select 1 from ${sql.identifier(table)} where slug = ${slug}) as taken`,
    ),
  );
  if (row?.taken)
    return new OpError("conflict", "Choose another address.", undefined);
}
