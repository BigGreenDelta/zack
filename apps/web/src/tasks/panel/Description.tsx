import { type Ref, useMemo } from "react";
import DraftEditor from "../../drafts/DraftEditor";
import { useT } from "../../i18n";
import { ApiError, op } from "../../lib/api";
import { publishChecks } from "../../wiki/checks";
import type { TaskDetail } from "../model";

const row = (task: Pick<TaskDetail, "updatedAt" | "body">) => ({
  bodyMd: task.body ?? "",
  updatedAt: task.updatedAt,
});

export default function Description({
  task,
  ref,
}: {
  task: TaskDetail;
  ref: Ref<() => Promise<boolean>>;
}) {
  const t = useT();
  const value = useMemo(() => row(task), [task]);
  return (
    <DraftEditor
      ref={ref}
      target={{ kind: "task", id: task.id }}
      value={value}
      label={t("webTasks.descriptionLabel")}
      placeholder={t("webTasks.descriptionPlaceholder")}
      writeFields={async (old, body, baseline) => {
        if (body === undefined) return null;
        const tick = publishChecks(old.bodyMd, baseline, body);
        if (tick === undefined) return null;
        try {
          const saved = await op("task.update", {
            id: task.num,
            body: tick,
            expectedBody: old.bodyMd,
          });
          return { saved: row(saved) };
        } catch (error) {
          if (!(error instanceof ApiError && error.code === "conflict"))
            throw error;
          return { stale: row(await op("task.get", { id: task.num })) };
        }
      }}
    />
  );
}
