import type { QueryClient } from "@tanstack/react-query";
import { useSearch } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { useT } from "../i18n";
import { useScope } from "../keyboard/registry";
import { taskGone, taskQuery, useTask } from "./queries";
import { FullPage } from "./TaskDisplay";
import { PanelBody } from "./TaskPanel";
import { taskNumber } from "./task-link";
import "./task-page.css";

export function TaskPage({ taskRef }: { taskRef: string }) {
  const num = taskNumber(taskRef);
  return <TaskPageBody key={num} num={num} />;
}

function TaskPageBody({ num }: { num: number | undefined }) {
  const t = useT();
  const { t: panel } = useSearch({ strict: false });
  useScope("panel", !!num && !panel);
  const { data, error, isFetching, isFetchedAfterMount } = useTask(num);
  // Guard typing only while the request already in flight on entry settles.
  const [refreshingOnEntry] = useState(isFetching);
  useScope(
    "modal",
    refreshingOnEntry && !isFetchedAfterMount && isFetching && !panel,
  );
  const title = titleFor(data, error);
  useEffect(() => {
    document.title = title;
  }, [title]);
  if (!num)
    return (
      <p className="p-10 text-center text-body text-text-2">
        {t("webTasks.taskNotFound")}
      </p>
    );
  return (
    <FullPage.Provider value>
      <article className="task-page relative mx-auto flex min-w-0 flex-col tabular-nums wrap-anywhere h-full [&_button]:touch-manipulation">
        <PanelBody num={num} />
      </article>
    </FullPage.Provider>
  );
}

function titleFor(
  task: { num: number; title: string } | null | undefined,
  error: unknown,
) {
  return task && !taskGone(error) ? `Z-${task.num} ${task.title}` : "Zack";
}

export async function taskPageTitle(client: QueryClient, ref: string) {
  const num = taskNumber(ref);
  if (!num) return "Zack";
  // Open from a panel immediately. The page refreshes stale data in place.
  const query = taskQuery(num);
  const task = await client
    .query({ ...query, staleTime: "static" })
    .catch(() => null);
  return titleFor(task, client.getQueryState(query.queryKey)?.error);
}
