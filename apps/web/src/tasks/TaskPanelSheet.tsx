import { useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { useT } from "../i18n";
import { part } from "../lib/part";
import { useOpenTask } from "../shell/shell-state";
import { Sheet } from "../ui/Dialog";
import { taskId } from "./model";
import { useTask } from "./queries";

const PanelBody = part(() => import("./TaskPanel").then((m) => m.PanelBody));

/** The task panel. Opens on any page when the URL has `?t=<num>`. */
export function TaskPanel() {
  const t = useT();
  const search: { t?: number } = useSearch({ strict: false });
  const openTask = useOpenTask();
  const [shown, setShown] = useState(search.t);
  if (search.t !== undefined && search.t !== shown) setShown(search.t);
  const task = useTask(shown);
  return (
    <Sheet
      open={search.t !== undefined}
      onOpenChange={(open) => !open && openTask(undefined)}
      title={
        shown
          ? t("webTasks.taskTitle", {
              taskId: taskId(task.error ? shown : (task.data ?? shown)),
            })
          : t("webTasks.task")
      }
      onClosed={() => {
        if (search.t === undefined) setShown(undefined);
      }}
    >
      <div
        inert={search.t === undefined}
        className="contents tabular-nums wrap-anywhere [&_button]:touch-manipulation"
      >
        {shown !== undefined && <PanelBody key={shown} num={shown} />}
      </div>
    </Sheet>
  );
}
