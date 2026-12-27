import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { openSettingsAt } from "../settings/settings-place";
import { useMe, useProjects } from "../shell/data";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import {
  type Ask,
  type Candidate,
  type Dashboard,
  type PickRow,
  requestState,
} from "./chores";
import { signInHash } from "./sign-in-links";

type Requests = Dashboard["requests"];

export function ChoreRequest({
  ask,
  requests,
  own,
}: {
  ask: Ask;
  requests: Requests;
  own?: boolean;
}) {
  const t = useT();
  const client = useQueryClient();
  const send = useMutation({
    mutationFn: async (cancel?: string) => {
      if (cancel) await op("ai.chore_decide", { id: cancel, allow: false });
      else if (own)
        await op("ai.chore_switch", { agent: ask.agent, enabled: true });
      else await op("ai.chore_request", ask);
    },
    onSettled: () =>
      Promise.all(
        ["ai.chores", "inbox.list"].map((name) =>
          client.invalidateQueries({ queryKey: ["op", name] }),
        ),
      ),
  });
  const state = requestState(requests, ask);
  if (state === "requested") {
    const pending = requests.find(
      (r) =>
        r.agent === ask.agent && r.kind === "enable" && r.state === "requested",
    );
    return (
      <>
        <span role="status" className="text-text-2">
          {t("webAgents.choreRequested")}
        </span>
        {pending && (
          <Button
            size="sm"
            variant="ghost"
            disabled={send.isPending}
            onClick={() => send.mutate(pending.id)}
          >
            {t("webAgents.choreCancel")}
          </Button>
        )}
        <FieldMessage>
          {send.isError ? errorText(send.error) : null}
        </FieldMessage>
      </>
    );
  }
  return (
    <>
      {state === "declined" && (
        <span className="text-text-2">{t("webAgents.choreDeclined")}</span>
      )}
      <Button
        size="sm"
        disabled={state === "busy" || send.isPending}
        onClick={() => send.mutate(undefined)}
      >
        {t(
          own
            ? "webAgents.choreEnable"
            : ask.project || ask.connection
              ? "webAgents.choreAccess"
              : "webAgents.choreRequest",
        )}
      </Button>
      <FieldMessage>{send.isError ? errorText(send.error) : null}</FieldMessage>
    </>
  );
}

const line =
  "flex min-h-10 flex-wrap items-center justify-between gap-x-3 gap-y-2";

export function ChoreAccess({
  who,
  rows,
  requests,
}: {
  who?: Candidate;
  rows: PickRow[];
  requests: Requests;
}) {
  const t = useT();
  const me = useMe();
  const { bySlug } = useProjects();
  const reasons = new Set(rows.flatMap((p) => p.warnings.map((w) => w.reason)));
  if (!reasons.size) return null;
  if (!who)
    return (
      <p className="text-meta text-bernstein">{t("webAgents.choreDisabled")}</p>
    );
  const { agent, person, readOnlyConnections } = who;
  const missing = [...new Set(rows.flatMap((p) => p.requestable))];
  const groups = reasons.has("person_access");
  const name = (slug: string | null) =>
    slug ? (bySlug.get(slug)?.name ?? slug) : t("webAgents.choreEverything");
  const request = (ask: Ask) => <ChoreRequest ask={ask} requests={requests} />;
  return (
    <div className="flex flex-col gap-1.5 rounded-control bg-fill-1 px-3 py-2 text-meta text-text-2 [overflow-wrap:anywhere]">
      {rows
        .filter((p) => p.hidden)
        .map((p) => (
          <p key={p.project} className="text-bernstein">
            {t("webAgents.choreHidden", {
              hidden: p.hidden,
              total: p.total,
              scope: name(p.project),
            })}
          </p>
        ))}
      {groups && (
        <div className={line}>
          <p className="min-w-36 flex-1">
            {t("webAgents.choreGroups", { person })}
          </p>
          <Button size="sm" onClick={() => openSettingsAt("groups")}>
            {t("groups.title")}
          </Button>
        </div>
      )}
      {reasons.has("switch_off") && (
        <div className={line}>
          <p>{t("webAgents.choreOff", { person })}</p>
          {who.personId === me.id ? (
            <ChoreRequest ask={{ agent }} requests={requests} own />
          ) : (
            !groups && request({ agent })
          )}
        </div>
      )}
      {reasons.has("read_only") && (
        <>
          <p>
            {t(
              readOnlyConnections.length
                ? "webAgents.choreRead"
                : "webAgents.choreConnect",
              { person },
            )}
          </p>
          {!groups &&
            readOnlyConnections.map((connection) => (
              <div key={connection} className={line}>
                <Link
                  to="/agents"
                  hash={signInHash(connection)}
                  className="font-mono underline underline-offset-2"
                >
                  {connection.slice(0, 8)}
                </Link>
                {request({ agent, connection })}
              </div>
            ))}
        </>
      )}
      {missing.length > 0 && (
        <>
          <p>{t("webAgents.choreExcluded", { person })}</p>
          {missing.map((project) => (
            <div className={line} key={project}>
              <span className="text-text">{name(project)}</span>
              {request({ agent, project })}
            </div>
          ))}
        </>
      )}
      {reasons.has("hidden_pages") && !groups && !missing.length && (
        <p>{t("webAgents.choreCheck", { person })}</p>
      )}
    </div>
  );
}
