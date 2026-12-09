import { createFileRoute } from "@tanstack/react-router";
import { t as translate } from "@zack/i18n";
import { useLanguage, useT } from "../../i18n";
import { opQuery } from "../../lib/api";
import { useActors, useProjects } from "../../shell/data";
import { NewTaskButton } from "../../shell/NewTaskButton";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useOpenTask } from "../../shell/shell-state";
import { useTaskActions } from "../../tasks/actions";
import { weightKey } from "../../tasks/labels";
import { dueLabel, type TaskFilter, taskId } from "../../tasks/model";
import { useTasks } from "../../tasks/queries";
import { AudioPlayer } from "../../tasks/VoiceMemo";
import { Avatar } from "../../ui/Avatar";
import { Bead } from "../../ui/Bead";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";

const filter: TaskFilter = {
  assignee: null,
  statuses: ["todo", "backlog", "doing"],
  limit: 500,
};

export const Route = createFileRoute("/_app/pinnwand")({
  loader: ({ context }) =>
    context.queryClient.query(opQuery("task.list", filter)),
  head: ({ match }) => ({
    meta: [
      {
        title: translate(match.context.language, "webRoutes.pinboardPageTitle"),
      },
    ],
  }),
  component: Pinnwand,
});

function Pinnwand() {
  const t = useT();
  const language = useLanguage();
  const { tasks } = useTasks(filter);
  const projects = useProjects();
  const actors = useActors();
  const openTask = useOpenTask();
  const actions = useTaskActions();
  return (
    <PageColumn>
      <PageHeader
        title={t("nav.pinboard")}
        meta={
          tasks.length === 0
            ? t("webRoutes.pinboardEmptyMeta")
            : t("webRoutes.pinboardCountMeta", { count: tasks.length })
        }
      />
      {tasks.length === 0 && (
        <EmptyState
          hint={t("webRoutes.pinboardEmptyHint")}
          action={<NewTaskButton label={t("webRoutes.pinboardAddAction")} />}
        >
          {t("webRoutes.pinboardEmpty")}
        </EmptyState>
      )}
      <ul className="grid gap-3 sm:grid-cols-2">
        {tasks.map((task) => {
          const project = task.project
            ? projects.bySlug.get(task.project)
            : undefined;
          const creator = actors.byHandle.get(task.creator);
          return (
            <li
              key={task.id}
              className="glass-tile relative flex min-w-0 flex-col gap-2.5 rounded-[20px] p-[18px] pt-4"
            >
              {task.priority === "high" && (
                <span
                  role="img"
                  aria-label={t("webViews.highPriority")}
                  className="edge-glut absolute top-5 bottom-5 left-0 w-[3px] rounded-full"
                />
              )}
              <p className="flex min-w-0 items-center gap-[7px] text-meta text-text-2">
                {project && (
                  <>
                    <Bead hue={projects.hue(project.slug)} />
                    <span className="truncate">{project.name}</span>
                  </>
                )}
                <span className="ml-auto shrink-0 font-mono text-[12px] text-text-3">
                  {taskId(task.num)}
                </span>
              </p>
              <button
                type="button"
                onClick={() => openTask(task.num)}
                className="min-h-11 self-start rounded-[6px] text-left text-[17.5px] leading-[23px] font-semibold tracking-[-0.01em] break-words text-balance outline-none hover-fine:underline focus-visible:outline-solid"
              >
                {task.title}
              </button>
              {task.blocker && (
                <p className="line-clamp-2 text-meta text-bernstein">
                  {t("webRoutes.pinboardBlocked", { blocker: task.blocker })}
                </p>
              )}
              {task.preview && (
                <p className="line-clamp-3 break-words text-body text-text-2">
                  {task.preview}
                </p>
              )}
              {task.voiceFileId && <AudioPlayer fileId={task.voiceFileId} />}
              <div className="mt-auto flex items-center gap-2.5 pt-2">
                {creator && <Avatar actor={creator} size="sm" />}
                <span className="min-w-0 flex-1 truncate text-meta text-text-2">
                  {creator &&
                    t("webRoutes.pinboardBy", {
                      name:
                        creator.kind === "agent"
                          ? creator.handle
                          : creator.name.split(" ")[0],
                    })}
                  {t(weightKey[task.weight])}
                  {task.dueOn &&
                    t("webRoutes.pinboardDue", {
                      date: dueLabel(task.dueOn, undefined, language),
                    })}
                </span>
                <Button
                  variant="secondary"
                  size="md"
                  className="max-sm:h-11 max-sm:px-5 pointer-coarse:h-11 pointer-coarse:px-5"
                  onClick={() => void actions.claim(task)}
                >
                  {t("webRoutes.pinboardClaim")}
                </Button>
              </div>
            </li>
          );
        })}
      </ul>
    </PageColumn>
  );
}
