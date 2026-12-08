import { createFileRoute } from "@tanstack/react-router";
import { opQuery } from "../../lib/api";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { useOpenTask, useShell } from "../../shell/shell-state";
import { useTaskActions } from "../../tasks/actions";
import { type TaskFilter, taskId, weightLabel } from "../../tasks/model";
import { useTasks } from "../../tasks/queries";
import { AudioPlayer } from "../../tasks/VoiceMemo";
import { Button } from "../../ui/Button";
import { IconPlus } from "../../ui/icons";

const filter: TaskFilter = {
  assignee: null,
  statuses: ["todo", "backlog", "doing"],
  limit: 500,
};

export const Route = createFileRoute("/_app/pinnwand")({
  loader: ({ context }) =>
    context.queryClient.query(opQuery("task.list", filter)),
  head: () => ({ meta: [{ title: "Pinnwand · Zack" }] }),
  component: Pinnwand,
});

function Pinnwand() {
  const { tasks } = useTasks(filter);
  const { openComposer } = useShell();
  const openTask = useOpenTask();
  const actions = useTaskActions();
  return (
    <PageColumn>
      <PageHeader
        title="Pinnwand"
        actions={
          <Button
            size="sm"
            icon={<IconPlus />}
            onClick={() => openComposer({ pinnwand: true })}
          >
            Aufgabe anlegen
          </Button>
        }
      />
      {tasks.length === 0 && (
        <p className="text-body text-text-2">Die Pinnwand ist leer.</p>
      )}
      <ul className="grid gap-3 sm:grid-cols-2">
        {tasks.map((task) => (
          <li
            key={task.id}
            className="flex min-w-0 flex-col gap-2 rounded-card border border-line bg-surface p-3.5"
          >
            <p className="text-meta text-text-3">
              {taskId(task.num)} · {weightLabel[task.weight]}
            </p>
            <button
              type="button"
              onClick={() => openTask(task.num)}
              className="self-start break-words text-left text-body font-medium outline-none hover-fine:underline focus-visible:underline"
            >
              {task.title}
            </button>
            {task.preview && (
              <p className="break-words text-meta text-text-2">
                {task.preview}
              </p>
            )}
            {task.voiceFileId && <AudioPlayer fileId={task.voiceFileId} />}
            <Button
              className="mt-auto self-start"
              size="sm"
              onClick={() => void actions.claim(task)}
            >
              Nehme ich
            </Button>
          </li>
        ))}
      </ul>
    </PageColumn>
  );
}
