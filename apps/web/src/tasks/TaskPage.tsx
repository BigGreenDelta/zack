import type { QueryClient } from "@tanstack/react-query";
import { useSearch } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { useT } from "../i18n";
import { useScope } from "../keyboard/registry";
import { taskId } from "./model";
import { taskGone, taskQuery, useTask } from "./queries";
import { FullPage } from "./TaskDisplay";
import { PanelBody } from "./TaskPanel";
import { taskAddress } from "./task-link";
import "./task-page.css";

export function TaskPage({ taskRef }: { taskRef: string }) {
  const address = taskAddress(taskRef);
  return <TaskPageBody key={address} address={address} />;
}

function TaskPageBody({
  address,
}: {
  address: ReturnType<typeof taskAddress>;
}) {
  const t = useT();
  const { t: panel } = useSearch({ strict: false });
  const { data, error, isFetching, isFetchedAfterMount } = useTask(address);
  const num =
    typeof address === "number"
      ? address
      : !taskGone(error)
        ? data?.num
        : undefined;
  useScope("panel", !!num && !panel);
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
  task: { num: number; key?: string; title: string } | null | undefined,
  error: unknown,
) {
  return task && !taskGone(error) ? `${taskId(task)} ${task.title}` : "Zack";
}

export async function taskPageTitle(client: QueryClient, ref: string) {
  const address = taskAddress(ref);
  if (!address) return "Zack";
  // Open from a panel immediately. The page refreshes stale data in place.
  const query = taskQuery(address);
  const task = await client
    .query({
      ...query,
      staleTime: typeof address === "number" ? "static" : 30_000,
    })
    .catch(() => null);
  const state = client.getQueryState(query.queryKey);
  if (task && typeof address === "string" && !taskGone(state?.error)) {
    const key = taskQuery(task.num).queryKey;
    const updatedAt = state?.dataUpdatedAt ?? 0;
    if (updatedAt > (client.getQueryState(key)?.dataUpdatedAt ?? 0))
      client.setQueryData(key, task, { updatedAt });
  }
  return titleFor(task, state?.error);
}
