import { and, eq, sql } from "drizzle-orm";
import { z } from "zod";
import type { LiveEvent } from "../contract.ts";
import { type Db, resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { OpError } from "../errors.ts";
import type { Audit } from "../events.ts";
import type { OpContext } from "../ops/define.ts";
import { forget } from "./loss.ts";

type Who = Pick<
  OpContext,
  "actor" | "via" | "proposed" | "connectionId" | "tokenLimit"
>;

/** The second yes: the call that opens a project is refused without it. */
export const openToEveryone = z
  .boolean()
  .optional()
  .describe(
    "Workspace owner only: confirm that the projects named in the refusal become visible to everyone.",
  );

/** Rights are for the owner in person: no agent, no limited token, and nothing an agent prepared. */
export const ownerInPerson = (ctx: Who) =>
  ctx.actor.role === "owner" && inPerson(ctx);
export const inPerson = (ctx: Who) =>
  ctx.actor.kind === "human" &&
  ctx.via !== "slack" &&
  !ctx.connectionId &&
  !ctx.tokenLimit &&
  !ctx.proposed;

export async function workspaceOwners(db: Db) {
  const rows = await db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(and(eq(s.actor.kind, "human"), eq(s.actor.role, "owner")));
  return rows.map(({ id }) => id);
}

/**
 * Entries about groups are for the owner in person, not for their agents.
 * Those about an agent's projects are for people, its own person too.
 */
export const visibleGroupEvent = (ctx: Who) =>
  ownerInPerson(ctx)
    ? sql`true`
    : inPerson(ctx)
      ? sql`${s.event.op} not like 'group.%'`
      : sql`${s.event.op} !~ '^(group|access)[.]'`;

/**
 * Any write may be asked for a second yes, because any may move content out of
 * a closed project. Most operations do not know the field: it is taken out
 * before they check their input.
 */
export function takeYes(
  operation: { kind: string; input: z.ZodObject },
  input: unknown,
): { input: unknown; yes: boolean } {
  if (
    operation.kind === "read" ||
    !input ||
    typeof input !== "object" ||
    !("openToEveryone" in input) ||
    input.openToEveryone !== true
  )
    return { input, yes: false };
  const { openToEveryone: _yes, ...rest } = input;
  return {
    input: "openToEveryone" in operation.input.shape ? input : rest,
    yes: true,
  };
}

/** Names for people; a project deleted for good is named by its history. */
async function names(db: Db, ids: string[]) {
  return resultRows<{ name: string }>(
    await db.execute(sql`select coalesce(p.name,
        (select coalesce(e.before, e.after)->>'name' || ' (deleted)' from event e where e.entity = 'project' and e.entity_id = i.id
          and coalesce(e.before, e.after) ? 'slug' order by e.created_at desc limit 1), 'A deleted project') as name
      from unnest(${sql.param(`{${ids.join(",")}}`)}::uuid[]) i(id) left join project p on p.id = i.id order by 1`),
  ).map((row) => row.name);
}

/**
 * Runs after every write, with the full role. If the write changed who may see
 * what (the triggers `acl_rights` and `acl_opened` in install.ts know), it
 * - refuses to open a closed project, or content of one, without a second yes,
 * - leaves a move that changes who sees a project to the workspace owner, and
 *   lets an Admin change levels only where they have Admin, and
 * - ends the open streams and waits of the people it concerns.
 */
export async function settleRights(
  ctx: Who & { db: Db },
  op: string,
  input: unknown,
  yes: boolean,
  audit: Audit,
) {
  if (process.env.ZACK_ACL === "off") return;
  const { db } = ctx;
  const [state] = resultRows<{ before: string; moved: string }>(
    await db.execute(
      sql`select coalesce(current_setting('zack.rights', true), '') as before, coalesce(current_setting('zack.opened', true), '') as moved`,
    ),
  );
  if (!state.before && !state.moved) return;
  const [{ gone, came, left }] = resultRows<
    Record<"gone" | "came" | "left", string[]>
  >(
    await db.execute(sql`with b as (select unnest(nullif(${state.before}, '')::text[]) x), a as (select unnest(acl.rights()) x where ${state.before} <> '')
      select array(select x from b except select x from a) as gone, array(select x from a except select x from b) as came,
        array(select unnest(nullif(${state.moved}, '')::text[])) as left, set_config('zack.rights', '', true), set_config('zack.opened', '', true)`),
  );
  const opened = gone
    .filter((x) => x.startsWith("closed:"))
    .map((x) => x.slice("closed:".length));
  // Still closed, but some of its content is now where everyone sees it.
  const content = left.filter((id) => !opened.includes(id));
  const inPerson = ownerInPerson(ctx);
  if ((opened.length || content.length) && !(yes && inPerson)) {
    const projects = await names(db, opened);
    const contentOf = await names(db, content);
    const what = [
      ...projects,
      ...(contentOf.length ? [`content of ${contentOf.join(", ")}`] : []),
    ].join(", ");
    if (!inPerson)
      throw new OpError(
        "forbidden",
        `Only a workspace owner may make ${what} visible to everyone.`,
        "Ask a workspace owner to do this.",
      );
    const next = {
      op,
      input: { ...(input as object), openToEveryone: true },
    };
    throw new OpError(
      "conflict",
      `This would make ${what} visible to everyone.`,
      `If that is what you want, repeat the call with "openToEveryone": true.`,
      {
        blockers: [
          { kind: "projects that would open", examples: projects },
          { kind: contentWouldOpen, examples: contentOf },
        ]
          .filter(({ examples }) => examples.length)
          .map((item) => ({ ...item, count: item.examples.length })),
        next: [next],
      },
    );
  }
  // "<person>:<project>:0" stands for someone who does not see the project.
  const changed = [...gone, ...came]
    .map((x) => x.split(":"))
    .filter(([who]) => who !== "closed");
  if (changed.length && !inPerson) {
    // An agent's own projects are its person's choice, and a subproject comes
    // with its parent: only what other people may do counts here.
    const human = new Set(
      resultRows<{ id: string }>(
        await db.execute(sql`select id from actor where kind = 'human'`),
      ).map(({ id }) => id),
    );
    const people = changed.filter(([who]) => human.has(who));
    const called = async (rows: string[][]) =>
      (await names(db, [...new Set(rows.map(([, id]) => id))])).join(", ");
    // Setting a group's level is for the project's Admin (ops/groups.ts), but
    // not in a subproject that has taken Admin away from them.
    const before = new Set(state.before.slice(1, -1).split(","));
    const beyond = people.filter(([, id]) =>
      [0, 1, 2].some((level) => before.has(`${ctx.actor.id}:${id}:${level}`)),
    );
    if (beyond.length)
      throw new OpError(
        "forbidden",
        `This would also change who may do what in ${await called(beyond)}, where you do not have Admin.`,
        "Ask a workspace owner to do this.",
      );
    const moved = people.filter(([, , level]) => level === "0");
    if (moved.length && op !== "group.project")
      throw new OpError(
        "forbidden",
        `Only a workspace owner may change who sees ${await called(moved)}.`,
        "Other people see the place it would move to. Ask a workspace owner to move it.",
      );
  }
  // Who sees a project no longer: a new "0" for this person or agent.
  await forget(db, [
    ...new Set(
      came
        .map((x) => x.split(":"))
        .filter(([who, , level]) => who !== "closed" && level === "0")
        .map(([who]) => who),
    ),
  ]);
  const people = new Set(
    [...gone, ...came]
      .filter((x) => !x.startsWith("closed:"))
      .map((x) => x.split(":")[0]),
  );
  if (people.size)
    audit.events.push({
      entity: accessEntity,
      id: "",
      op,
      actorId: null,
      audience: [...people],
    });
}

const accessEntity = "access";
/** The browser asks another question for these (second-yes.ts). */
const contentWouldOpen = "projects whose content would open";

/** Whether this live event says that the reader's own rights changed. */
export function rightsChanged(event: LiveEvent, actor: OpContext["actor"]) {
  return (
    event.entity === accessEntity &&
    !!event.audience?.some((id) => id === actor.id || id === actor.ownerId)
  );
}
