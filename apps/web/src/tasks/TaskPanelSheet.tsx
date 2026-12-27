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
  const panel = useSearch({
    strict: false,
    select: ({ t }) => (typeof t === "number" ? t : undefined),
  });
  const openTask = useOpenTask();
  const [shown, setShown] = useState(panel);
  if (panel !== undefined && panel !== shown) setShown(panel);
  const task = useTask(shown);
  return (
    <Sheet
      open={panel !== undefined}
      onOpenChange={(open) => !open && openTask(undefined)}
      title={
        shown
          ? t("webTasks.taskTitle", {
              taskId: taskId(task.error ? shown : (task.data ?? shown)),
            })
          : t("webTasks.task")
      }
      onClosed={() => {
        if (panel === undefined) setShown(undefined);
      }}
    >
      <div
        inert={panel === undefined}
        className="contents tabular-nums wrap-anywhere [&_button]:touch-manipulation"
      >
        {shown !== undefined && <PanelBody key={shown} num={shown} />}
      </div>
    </Sheet>
  );
}
