import { afterAll, beforeAll, expect, it } from "vitest";
import { needs, partlyAdmin } from "../../src/acl/needs.ts";
import * as w from "./world.ts";

/** Rows a person writes about themselves or for someone else to decide. */
const readingIsEnough = new Set([
  "agent_signal",
  "doc_pin",
  "doc_suggestion",
  "harness_session",
  "inbox_item",
  "relay_message",
  "run_signal_receipt",
  "session_subject",
  "time_favourite",
  "worker_delivery",
]);
const admin = "This needs the level Admin";
const create = "Only a workspace owner can create a project";

/**
 * Every write, by the same person with one level less than it takes: the list
 * in needs.ts and the rules of the database must say the same.
 */
export function agrees(
  level: "view" | "edit" | "admin",
  part: number,
  of: number,
  everyone = false,
) {
  beforeAll(async () => {
    await w.createWorld();
    if (level === "admin") return;
    // Tom gets the level himself, or as one of Everyone.
    await w.rights("group.project", {
      group: everyone ? "Everyone" : "Team",
      project: `plan-${w.management.word}`,
      level,
      openToEveryone: true,
    });
  }, 300_000);
  afterAll(() => w.database.close());

  it(`lets ${everyone ? "Everyone" : "a group"} with ${level} do what the list says (${part}/${of})`, async () => {
    const who = level === "admin" ? w.founder : w.tom;
    const wrong: string[] = [];
    const reached = new Set<string>();
    const refused = new Set<string>();
    for (const [index, op] of w.writes.entries()) {
      if (index % of !== part - 1) continue;
      const need = needs.get(op.name);
      for (const input of w.inputs(op, w.management, true)) {
        const { text, changed } = await w.attempt(
          who,
          op.name,
          input,
          w.management,
        );
        const what = `${op.name} (${need}) ${JSON.stringify(input)}`;
        const inside = changed.filter((key) => !key.startsWith("outside"));
        if (inside.length) reached.add(op.name);
        if (text.includes("This needs the level")) refused.add(op.name);
        if (changed.includes("outside project") && op.name !== "project.create")
          wrong.push(`${what} made or freed a project`);
        if (level === "view") {
          const more = inside.filter((key) => !readingIsEnough.has(key));
          if (more.length) wrong.push(`${what} changed ${more.join(", ")}`);
        }
        if (level === "edit") {
          if (inside.length && need === "admin")
            wrong.push(`${what} changed ${inside.join(", ")}`);
          if (inside.includes("ours_task_field"))
            wrong.push(`${what} changed the fields`);
          if (
            (text.includes(admin) || text.includes(create)) &&
            need !== "admin" &&
            !partlyAdmin.has(op.name)
          )
            wrong.push(`${what} needed more: ${text.slice(0, 160)}`);
        }
        if (level === "admin") {
          if (inside.length && (need === "none" || need === "owner"))
            wrong.push(`${what} changed ${inside.join(", ")}`);
          if (text.includes(admin) && !partlyAdmin.has(op.name))
            wrong.push(`${what} was refused: ${text.slice(0, 160)}`);
        }
      }
    }
    console.log(
      `${level} ${part}/${of}: reached ${[...reached].join(" ")}\nrefused ${[...refused].join(" ")}`,
    );
    expect(wrong).toEqual([]);
    expect((level === "view" ? refused : reached).size).toBeGreaterThan(8);
  }, 300_000);
}
