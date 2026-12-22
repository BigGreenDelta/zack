import { t } from "@zack/i18n";
import { and, eq, inArray, isNull } from "drizzle-orm";
import * as s from "../db/schema.ts";
import { Audit } from "../events.ts";
import { resolvedWorkspaceLanguage } from "../language.ts";
import type { RunContext } from "../ops/define.ts";
import { whoPicksUp } from "../ops/person-agent.ts";
import { createTask, transition } from "../ops/tasks.ts";
import {
  detectAiProblem,
  persistentProblem,
  translateAiProblem,
} from "./problem.ts";

type Source = typeof s.source.$inferSelect;

/** The server's own step inside a person's or agent's operation. */
const asZack = (run: RunContext, op: string) =>
  new Audit(run.db, {
    actorId: null,
    via: "system",
    op,
    at: run.now.toISOString(),
  });

/**
 * A source the model did not read stays stored, and one task asks for the
 * work: the uploader's agent (it hears of it like of any assignment), without
 * one the person. One per source, ever (stored on the source, so editing or
 * finishing the task changes nothing). For an agent the title is fixed and the
 * body names the source and how to fetch its text; for a voice note also the
 * task it belongs to. A person reads which note it is and what helps.
 *
 * No task where the person is told already: a voice note says so on its own
 * task, and a Slack thread offers the retry itself while that can help.
 * Returns the task's id, for `settleHandoff`.
 */
export async function handToAgent(
  run: RunContext,
  source: Source,
  reason: string,
  task?: { num: number },
) {
  const voice = source.kind === "voice";
  const doer = await whoPicksUp(run, source.createdBy);
  const lasting = persistentProblem(detectAiProblem(reason));
  if (
    !doer ||
    (!doer.agent && (voice || (source.meta?.slackJobId && !lasting)))
  )
    return;
  const [claimed] = await run.db
    .update(s.source)
    .set({ handedOffAt: run.now.toISOString() })
    .where(and(eq(s.source.id, source.id), isNull(s.source.handedOffAt)))
    .returning({ id: s.source.id });
  if (!claimed) return;
  const language = await resolvedWorkspaceLanguage(run.db);
  const [project] = source.projectId
    ? await run.db
        .select({ slug: s.project.slug })
        .from(s.project)
        .where(eq(s.project.id, source.projectId))
    : [];
  // Agents' bodies allow two sentences: the cause and the instruction.
  const cause =
    (translateAiProblem(reason, language) ?? reason).split(
      /(?<=[.!?])\s+/u,
    )[0] ?? "";
  const fetch = `zack source get ${source.id} --text`;
  const audit = asZack(run, voice ? "source.voice" : "source.ingest");
  const created = await createTask(
    { ...run, audit, actor: doer.person },
    {
      title: !doer.agent
        ? t(language, "sourceHandoff.personTitle", {
            title: Array.from(source.title).slice(0, 80).join(""),
          })
        : t(language, voice ? "sourceHandoff.voice" : "sourceHandoff.source"),
      body: !doer.agent
        ? t(
            language,
            lasting
              ? "sourceHandoff.personConnect"
              : "sourceHandoff.personRetry",
            { cause, fetch },
          )
        : voice
          ? t(language, "sourceHandoff.voiceInstruction", {
              cause,
              fetch,
              task: String(task?.num ?? "?"),
            })
          : t(language, "sourceHandoff.sourceInstruction", { cause, fetch }),
      project: project?.slug,
      assignee: doer.handle,
      weight: "easy",
      confirmed: true,
    },
    voice ? undefined : { id: source.id, draft: false },
  );
  await audit.flush(t("de", "serverErrors.auditAiHandedOff"));
  run.audit.adopt(audit);
  return created.id;
}

/** Read after all (a retry): the task that asked for it goes, unless somebody is on it. */
export async function settleHandoff(run: RunContext, source: Source) {
  const id = source.meta?.handoffTask;
  if (typeof id !== "string") return;
  const [task] = await run.db
    .select()
    .from(s.task)
    .where(and(eq(s.task.id, id), inArray(s.task.status, ["backlog", "todo"])));
  const [person] = task
    ? await run.db.select().from(s.actor).where(eq(s.actor.id, task.creatorId))
    : [];
  if (!task || !person) return;
  const audit = asZack(run, "task.status");
  await transition({ ...run, audit, actor: person }, task, "trash");
  await audit.flush("Zack read the source after all.");
  run.audit.adopt(audit);
}
