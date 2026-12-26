import type { QueryClient } from "@tanstack/react-query";
import { useSearch } from "@tanstack/react-router";
import { useT } from "../i18n";
import { useScope } from "../keyboard/registry";
import { taskQuery } from "./queries";
import { FullPage } from "./TaskDisplay";
import { PanelBody } from "./TaskPanel";
import { taskNumber } from "./task-link";
import "./task-page.css";

export function TaskPage({ taskRef }: { taskRef: string }) {
  const num = taskNumber(taskRef);
  const t = useT();
  const { t: panel } = useSearch({ strict: false });
  useScope("panel", !!num && !panel);
  if (!num)
    return (
      <p className="p-10 text-center text-body text-text-2">
        {t("webTasks.taskNotFound")}
      </p>
    );
  return (
    <FullPage.Provider value>
      <article className="task-page relative mx-auto flex min-w-0 flex-col tabular-nums wrap-anywhere h-full [&_button]:touch-manipulation">
        <PanelBody key={num} num={num} />
      </article>
    </FullPage.Provider>
  );
}

export async function taskPageTitle(client: QueryClient, ref: string) {
  const num = taskNumber(ref);
  const task = num && (await client.query(taskQuery(num)).catch(() => null));
  return task ? `Z-${task.num} ${task.title}` : "Zack";
}
