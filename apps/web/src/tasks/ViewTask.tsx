import type { ReactNode } from "react";
import { fieldText, isSet, useTaskFields } from "../fields/data";
import { useLanguage, useT } from "../i18n";
import { StoredText } from "../markdown/StoredText";
import { useActors, useMe, useProjects } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { ActorName, Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { Chip } from "../ui/Chip";
import { ringState, StateRing } from "../ui/StateRing";
import { useTaskKeyLookup } from "./key-index";
import {
  blockerText,
  priorityKey,
  sideKey,
  statusKey,
  weightKey,
} from "./labels";
import { dueLabel, showsSides, type TaskDetail } from "./model";
import { Comments } from "./panel/Comments";
import { History } from "./panel/History";
import { hasStand, TaskStand } from "./panel/Stand";
import { TaskTags } from "./panel/Tags";
import { TaskSections } from "./TaskSections";
import { VoiceMemo } from "./VoiceMemo";

/**
 * A task in a project the person has View in: everything there is to read,
 * and nothing the server would refuse. The panel shows this instead of its
 * own content, so that one stays as it is.
 */
export function ViewTask({
  task,
  header,
}: {
  task: TaskDetail;
  header: ReactNode;
}) {
  const keyFor = useTaskKeyLookup(
    !!task.links.length || !!task.blockedBy?.length,
  );
  const t = useT();
  const language = useLanguage();
  const me = useMe();
  const actors = useActors();
  const projects = useProjects();
  const openTask = useOpenTask();
  const fields = useTaskFields([task.project]) ?? [];
  const project = task.project ? projects.bySlug.get(task.project) : undefined;
  const assignee = task.assignee
    ? actors.byHandle.get(task.assignee)
    : undefined;
  const closed = task.status === "done" || task.status === "trash";
  const blocker = blockerText(t, task, keyFor);
  const others = task.links.map((link) =>
    link.from === task.num ? link.to : link.from,
  );
  return (
    <>
      {header}
      <TaskSections>
        <p className="text-meta text-text-2">{t("groups.viewOnly")}</p>
        <div className="flex flex-col gap-1.5">
          <h2 className="text-panel font-semibold tracking-[-0.018em] text-balance wrap-anywhere">
            {task.title}
          </h2>
          {task.body && (
            <StoredText className="text-body text-text-2">
              {task.body}
            </StoredText>
          )}
        </div>
        {!!task.options?.length && (
          <ul className="list-disc pl-5 text-body text-text-2">
            {task.options.map((option) => (
              <li key={option}>{option}</li>
            ))}
          </ul>
        )}
        {hasStand(task) && <TaskStand task={task} readOnly />}
        {task.voiceFileId && task.sourceId && (
          <VoiceMemo
            fileId={task.voiceFileId}
            sourceId={task.sourceId}
            num={task.num}
          />
        )}
        {blocker && !closed && (
          <p className="text-meta font-medium text-bernstein wrap-anywhere">
            {t("webViews.blockedPrefix")}
            {blocker}
          </p>
        )}
        <div data-task-fields className="flex flex-wrap items-center gap-1.5">
          <Chip icon={<StateRing state={ringState(task)} size={14} />}>
            {t(statusKey[task.status])}
          </Chip>
          <Chip
            icon={
              assignee && (
                <Avatar
                  actor={assignee}
                  size="xs"
                  me={assignee.handle === me.handle}
                />
              )
            }
          >
            {assignee ? <ActorName actor={assignee} /> : t("webTasks.noOneYet")}
          </Chip>
          {project && (
            <Chip icon={<Bead hue={projects.hue(project.slug)} />}>
              {project.name}
            </Chip>
          )}
          {showsSides(project) && task.side && (
            <Chip>{t(sideKey[task.side])}</Chip>
          )}
          {task.plannedOn && !closed && (
            <Chip>
              {t("webTasks.plannedDot", {
                date: dueLabel(task.plannedOn, undefined, language),
              })}
            </Chip>
          )}
          {task.dueOn && (
            <Chip>
              {t("webTasks.dueDot", {
                date: dueLabel(task.dueOn, undefined, language),
              })}
            </Chip>
          )}
          {task.priority !== "mid" && (
            <Chip>{t(priorityKey[task.priority])}</Chip>
          )}
          {task.weight !== "easy" && <Chip>{t(weightKey[task.weight])}</Chip>}
          {fields.map((field) => {
            const value = task.customFields?.[field.name] ?? null;
            return isSet(value) ? (
              <Chip key={field.id}>
                {field.kind === "checkbox"
                  ? field.name
                  : `${field.name} ${fieldText(field, value, language)}`}
              </Chip>
            ) : null;
          })}
          <TaskTags task={task} readOnly />
        </div>
        <Comments task={task} />
        {others.length > 0 && (
          <section className="flex flex-wrap items-center gap-1.5">
            <h3 className="text-meta font-semibold text-text-2">
              {t("webTasks.linkedHeading")}
            </h3>
            {others.map((num) => (
              <button
                key={num}
                type="button"
                onClick={() => openTask(num)}
                className="press rounded-control px-1.5 font-mono text-meta text-text-2 underline underline-offset-4 outline-none hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-11"
              >
                {keyFor(num)}
              </button>
            ))}
          </section>
        )}
        <History num={task.num} readOnly />
      </TaskSections>
    </>
  );
}
