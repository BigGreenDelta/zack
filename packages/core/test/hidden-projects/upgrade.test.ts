import { readFile } from "node:fs/promises";
import { sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { type Db, resultRows } from "../../src/db/index.ts";
import { everyoneId } from "../../src/db/schema-ours.ts";
import * as w from "./world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());

const file = new URL(
  "../../src/db/migrations-ours/0007_everyone.sql",
  import.meta.url,
);

it("shows nobody more after the migration to levels, and keeps the groups", async () => {
  const { db } = w.database;
  const run = (text: string) => db.execute(sql.raw(text));
  const levels = async (who: string) =>
    Object.fromEntries(
      resultRows<{ slug: string; level: number }>(
        await (db as Db).execute(
          sql`select p.slug, l.level from acl.levels(${who}::uuid) l join project p on p.id = l.project_id`,
        ),
      ).map(({ slug, level }) => [slug, level]),
    );
  // As it was before: no Everyone, and a group that has its name.
  await run(`delete from ours_group where id = '${everyoneId}'`);
  await run(
    `alter table ours_group_project drop constraint ours_group_project_level`,
  );
  await run(
    `update ours_group_project set level = 'edit' where level = 'admin'`,
  );
  await run(
    `alter table ours_group_project add constraint ours_group_project_level check (level in ('view', 'edit'))`,
  );
  await run(`update ours_group set name = 'everyone' where name = 'Team'`);
  await run(
    `insert into project (slug, name, tier) values ('without-group', 'Without a group', 'produkt')`,
  );
  for (const statement of (await readFile(file, "utf8")).split(
    "--> statement-breakpoint",
  ))
    await run(statement);
  // The projects with a group are as before, the one without is hidden.
  expect(await levels(w.tom.id)).toEqual({
    "plan-kolibriwort": 2,
    "plan-quarzmond": 0,
    "without-group": 0,
  });
  expect(await levels(w.founder.id)).toEqual({
    "plan-kolibriwort": 2,
    "plan-quarzmond": 2,
    "without-group": 0,
  });
  expect((await levels(w.boss.id))["without-group"]).toBe(3);
  const names = resultRows<{ name: string }>(
    await run(`select name from ours_group order by name collate "C"`),
  ).map(({ name }) => name);
  expect(names).toEqual([
    "Everyone",
    "Founders",
    expect.stringMatching(/^everyone [0-9a-f]{4}$/),
  ]);
});
