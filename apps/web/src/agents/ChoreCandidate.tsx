import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import { ChoreRequest } from "./ChoreAccess";
import { ChoreScope } from "./ChoreScope";
import {
  type Candidate,
  type Dashboard,
  liveChores,
  requestState,
} from "./chores";

export function ChoreCandidate({
  who,
  requests,
  editing,
  busy,
  onEdit,
  onSave,
}: {
  who: Candidate;
  requests: Dashboard["requests"];
  editing: boolean;
  busy: boolean;
  onEdit: (agent?: string) => void;
  onSave: (projects: string[] | null) => void;
}) {
  const t = useT();
  const { agent, person } = who;
  const me = useMe();
  const client = useQueryClient();
  const ask = !who.enabled && who.personId !== me.id;
  const state = requestState(requests, { agent });
  const request = useMutation({
    mutationFn: (projects: string[] | null) =>
      op("ai.chore_request", { agent, projects }),
    onSuccess: () => onEdit(),
    onSettled: () =>
      client.invalidateQueries({ queryKey: liveChores.queryKey }),
  });
  return (
    <div className="flex flex-col gap-1 py-2">
      <div className="flex min-h-11 flex-wrap items-center justify-between gap-2">
        <span>
          <span className="font-mono text-text">@{agent}</span> · @{person}
        </span>
        {state === "requested" ? (
          <ChoreRequest ask={{ agent }} requests={requests} />
        ) : (
          <>
            {ask && state === "declined" && (
              <span>{t("webAgents.choreDeclined")}</span>
            )}
            <Button
              size="sm"
              disabled={busy || request.isPending || (ask && state === "busy")}
              aria-expanded={editing}
              onClick={() => onEdit(agent)}
            >
              {t("webAgents.choreAdd")}
            </Button>
          </>
        )}
      </div>
      {!who.online && (
        <p>
          {t(
            Date.parse(who.pauseUntil ?? "") > Date.now()
              ? "webAgents.chorePaused"
              : "webAgents.choreOffline",
          )}
        </p>
      )}
      {editing && state !== "requested" && (
        <ChoreScope
          agent={agent}
          rows={[]}
          busy={busy || request.isPending}
          adding={who}
          request={ask}
          onCancel={() => onEdit()}
          onSave={ask ? request.mutate : onSave}
        />
      )}
      <FieldMessage>
        {request.isError ? errorText(request.error) : null}
      </FieldMessage>
    </div>
  );
}
