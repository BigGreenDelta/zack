import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { Button } from "../ui/Button";
import { toast } from "../ui/Toast";
import { timeAgo } from "./model";

type AgentRun = OpOutput<"run.list">[number];

const activeRuns = {
  ...opQuery("run.list", { active: true, limit: 500 }),
  refetchInterval: 30_000,
};

const outcome: Record<AgentRun["state"], string> = {
  running: "Lease abgelaufen",
  succeeded: "Zur Freigabe",
  blocked: "Blockiert",
  needs_input: "Wartet auf Antwort",
  cancelled: "Abgebrochen",
  lost: "Verbindung verloren",
};

function RunStatus({ run }: { run: AgentRun }) {
  const me = useMe();
  const client = useQueryClient();
  const cancel = useMutation({
    mutationFn: () => op("run.cancel", { id: run.id }),
    onSuccess: () => client.invalidateQueries({ queryKey: opKey("run.list") }),
    onError: (error) => toast.error(errorText(error)),
  });
  const canCancel = me.kind === "human" || me.handle === run.handle;
  return (
    <div className="relative z-10 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-meta text-text-2">
      <span className="min-w-0 break-words">
        {run.cancelRequestedAt
          ? run.executor === "t3"
            ? "Abbruch angefordert – in T3 stoppen"
            : "Abbruch angefragt"
          : "Läuft"}{" "}
        · @{run.handle} · {timeAgo(run.startedAt)}
      </span>
      {canCancel && !run.cancelRequestedAt && (
        <Button
          size="sm"
          variant="ghost"
          disabled={cancel.isPending}
          onClick={() => cancel.mutate()}
        >
          Abbrechen
        </Button>
      )}
    </div>
  );
}

export function TaskRunStatus({ task }: { task: number }) {
  const { data: run } = useQuery({
    ...activeRuns,
    select: (data) => data.find((candidate) => candidate.task === task),
  });
  return run && <RunStatus run={run} />;
}

export function TaskRunHistory({ task }: { task: number }) {
  const { data } = useQuery({
    ...opQuery("run.list", { task }),
    refetchInterval: 30_000,
  });
  if (!data?.length) return null;
  return (
    <section className="flex flex-col gap-2" aria-label="Agent-Läufe">
      <h3 className="text-eyebrow font-medium text-text-3 uppercase">
        Agent-Läufe
      </h3>
      <ul className="space-y-2">
        {data.map((run) => (
          <li
            key={run.id}
            className="rounded-card border border-line p-2 text-meta text-text-2"
          >
            {run.active ? (
              <RunStatus run={run} />
            ) : (
              <span>
                {outcome[run.state]} · @{run.handle} · {timeAgo(run.startedAt)}
              </span>
            )}
            {run.evidence && <p className="mt-1 break-words">{run.evidence}</p>}
            {run.url && (
              <a className="underline" href={run.url}>
                Pull Request
              </a>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

export function TeamRuns() {
  const { data } = useQuery(activeRuns);
  const open = useOpenTask();
  if (!data?.length) return null;
  return (
    <section
      className="mb-4 rounded-card border border-line p-3"
      aria-label="Aktive Agent-Läufe"
    >
      <h2 className="text-eyebrow font-medium text-text-3 uppercase">
        Aktive Agent-Läufe
      </h2>
      <ul className="mt-2 flex flex-col gap-2">
        {data.map((run) => (
          <li key={run.id}>
            <button
              type="button"
              className="text-left text-body text-text underline"
              onClick={() => open(run.task)}
            >
              Z-{run.task} · {run.title}
            </button>
            <RunStatus run={run} />
          </li>
        ))}
      </ul>
    </section>
  );
}
