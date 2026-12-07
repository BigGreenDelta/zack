import { useQuery } from "@tanstack/react-query";
import { lazy, Suspense, useEffect, useState } from "react";
import { opQuery } from "../lib/api";
import { EmptyState } from "../ui/EmptyState";

/** React Flow and dagre load only when a graph is actually shown. */
const GraphCanvas = lazy(() => import("./GraphCanvas"));

export const graphFrame =
  "h-[560px] w-full overflow-hidden rounded-panel border border-line max-sm:h-[440px]";

/**
 * Tasks as nodes, `task.links` as edges. Pass `project` to show one
 * project's tasks; without it, every linked open task. Without links there is
 * no canvas, just one line.
 */
export function TaskGraph({ project }: { project?: string }) {
  const { data: links } = useQuery(
    opQuery("task.links", project ? { project } : {}),
  );
  // The canvas measures the DOM, so it renders after hydration only.
  const [client, setClient] = useState(false);
  useEffect(() => setClient(true), []);

  if (!links) return <div className="min-h-48" />;
  if (!links.length)
    return (
      <EmptyState>
        {project
          ? "Keine Verknüpfungen in diesem Projekt."
          : "Noch keine Verknüpfungen."}
      </EmptyState>
    );
  const frame = <div className={graphFrame} />;
  if (!client) return frame;
  return (
    <Suspense fallback={frame}>
      <GraphCanvas project={project} links={links} />
    </Suspense>
  );
}
