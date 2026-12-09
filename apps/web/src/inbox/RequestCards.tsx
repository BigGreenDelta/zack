import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { renderRequestCopy } from "@zack/core/inbox-copy";
import { fieldLimits } from "@zack/core/text-limits";
import { useState } from "react";
import { AutonomyLabel } from "../agents/Autonomy";
import { useLanguage } from "../i18n";
import { errorText, op, opQuery } from "../lib/api";
import { useActors, useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { HandoffThread } from "./HandoffThread";

const date = new Intl.DateTimeFormat("de-DE", {
  dateStyle: "short",
  timeStyle: "short",
  timeZone: "Europe/Berlin",
});
const fullDate = (at: string) => date.format(new Date(at));

export function RequestLog({ task }: { task?: number }) {
  const { data } = useQuery(
    opQuery(
      "request.list",
      task === undefined ? { open: true, limit: 50 } : { task },
    ),
  );
  const language = useLanguage();
  const rows =
    data?.requests.map((row) => renderRequestCopy(row, language)) ?? [];
  if (!rows.length)
    return task === undefined ? (
      <p className="text-text-2">Keine offenen Anfragen.</p>
    ) : null;
  return (
    <section className="grid gap-2">
      {task !== undefined && <h3 className="font-semibold">Anfragen</h3>}
      <ul className="grid gap-2">
        {rows.map((row) => (
          <li
            key={row.id}
            className="glass-tile rounded-[14px] p-3 wrap-anywhere"
          >
            <Link to="/inbox" search={{ r: row.id }} className="font-semibold">
              {row.question.question}
            </Link>
            <p className="text-meta text-text-2">
              @{row.from} · {row.to ? `@${row.to}` : "An dich"} ·{" "}
              {fullDate(row.createdAt)}
              {row.state === "fallback"
                ? " · Frist abgelaufen"
                : row.state === "pending" && !row.decision
                  ? " · Wartet"
                  : ""}
            </p>
            {row.question.withdrawal && (
              <p>
                Zurückgezogen von @{row.question.withdrawal.by} ·{" "}
                {row.question.withdrawal.reason}
              </p>
            )}
            {row.answer && <p>{row.answer}</p>}
            {row.evidence && (
              <p className="text-meta text-text-2">Beleg · {row.evidence}</p>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

export function HandoffLog() {
  const me = useMe();
  const language = useLanguage();
  const actors = useActors();
  const client = useQueryClient();
  const [outgoing, setOutgoing] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [reason, setReason] = useState("");
  const [cursors, setCursors] = useState<string[]>([]);
  const before = cursors.at(-1);
  const {
    data,
    isPending,
    isError,
    error: dataError,
  } = useQuery(
    opQuery("request.list", {
      ...(outgoing ? { outgoing: true } : { handoffs: true }),
      limit: 15,
      before,
    }),
  );
  const stop = useMutation({
    mutationFn: (input: { id: string; reason?: string }) =>
      op("request.stop", input),
    onSuccess: async () => {
      setEditing(null);
      setReason("");
      await client.invalidateQueries({ queryKey: ["op"] });
    },
  });
  return (
    <>
      <div className="flex flex-wrap gap-2">
        {(
          [
            ["Übergaben", false],
            ["Offene eigene Anfragen", true],
          ] as const
        ).map(([label, mode]) => (
          <Button
            key={label}
            aria-pressed={outgoing === mode}
            onClick={() => {
              setOutgoing(mode);
              setCursors([]);
              setEditing(null);
              setReason("");
              stop.reset();
            }}
          >
            {label}
          </Button>
        ))}
      </div>
      {isError && <p role="alert">{errorText(dataError)}</p>}
      {isPending && <p>Anfragen werden geladen …</p>}
      {data && !data.requests.length && (
        <p className="text-text-2">
          {outgoing ? "Keine offenen eigenen Anfragen." : "Keine Übergaben."}
        </p>
      )}
      <ul className="grid gap-2">
        {data?.requests.map((request) => {
          const row = renderRequestCopy(request, language);
          const canStop =
            [row.ownerId, row.reviewerId].includes(me.id) &&
            !row.stoppedAt &&
            (row.state === "pending" ||
              (row.state === "answered" &&
                (row.secretRef || row.handoff?.slot) &&
                row.decision !== "denied" &&
                !row.closedAt));
          const status = {
            submitted: "Wartet auf passenden Agent",
            working: "In Übergabe",
            input_required: "Braucht eine Entscheidung",
            completed: "Abgeschlossen",
            rejected: "Abgelehnt",
            canceled: "Gestoppt",
            failed: "Frist abgelaufen",
          }[row.status];
          return (
            <li
              key={row.id}
              className="glass-tile grid gap-1 rounded-[14px] p-3 wrap-anywhere"
            >
              {outgoing ? (
                <span className="font-semibold">{row.question.question}</span>
              ) : (
                <Link
                  to="/inbox"
                  search={{ r: row.id }}
                  className="font-semibold"
                >
                  {row.question.question}
                </Link>
              )}
              <p className="text-meta text-text-2">
                @{row.from}
                {row.to
                  ? ` → @${row.to}`
                  : !row.handoff && actors.byId.get(row.ownerId)
                    ? ` → @${actors.byId.get(row.ownerId)?.handle}`
                    : ""}{" "}
                · {row.question.withdrawal ? "Zurückgezogen" : status} ·{" "}
                {fullDate(row.createdAt)}
              </p>
              {row.autonomy && (
                <p className="text-meta text-text-2">
                  <AutonomyLabel preset={row.autonomy} />
                </p>
              )}
              {row.handoff?.slot && (
                <p className="text-meta text-text-2">
                  Ziel · {row.handoff.slot}
                </p>
              )}
              {!row.handoff?.slot && row.handoff?.form === "credential" && (
                <p className="text-meta text-text-2">
                  Ziel · privater Abruf durch @{row.from}
                </p>
              )}
              {row.question.withdrawal && (
                <p>
                  Zurückgezogen von @{row.question.withdrawal.by} ·{" "}
                  {row.question.withdrawal.reason}
                </p>
              )}
              {row.handoff?.thread?.length ? (
                <HandoffThread turns={row.handoff.thread} />
              ) : null}
              {row.answer && !row.handoff?.thread?.at(-1)?.final && (
                <p>{row.answer}</p>
              )}
              {row.evidence && (
                <p className="text-meta text-text-2">{row.evidence}</p>
              )}
              {outgoing &&
                (editing === row.id ? (
                  <form
                    className="grid gap-2"
                    onSubmit={(event) => {
                      event.preventDefault();
                      if (reason.trim())
                        stop.mutate({ id: row.id, reason: reason.trim() });
                    }}
                  >
                    <label className="grid gap-1">
                      Grund für den Rückzug
                      <input
                        required
                        maxLength={fieldLimits.requestStopReason}
                        value={reason}
                        onChange={(event) => setReason(event.target.value)}
                        className="rounded-control bg-fill-1 px-3 py-2"
                      />
                    </label>
                    <div className="flex gap-2">
                      <Button
                        type="submit"
                        disabled={!reason.trim() || stop.isPending}
                      >
                        Rückzug bestätigen
                      </Button>
                      <Button type="button" onClick={() => setEditing(null)}>
                        Abbrechen
                      </Button>
                    </div>
                  </form>
                ) : (
                  <Button
                    onClick={() => {
                      setEditing(row.id);
                      setReason("");
                      stop.reset();
                    }}
                  >
                    Zurückziehen
                  </Button>
                ))}
              {!outgoing && canStop && (
                <Button
                  className="min-h-10 justify-self-start"
                  disabled={stop.isPending}
                  onClick={() => stop.mutate({ id: row.id })}
                >
                  {row.state === "pending" ? "Stoppen" : "Lieferung sperren"}
                </Button>
              )}
              {stop.isError && stop.variables?.id === row.id && (
                <p role="alert">{errorText(stop.error)}</p>
              )}
            </li>
          );
        })}
      </ul>
      {(before || data?.before) && (
        <div className="flex gap-2">
          {before && (
            <Button onClick={() => setCursors(cursors.slice(0, -1))}>
              Neuere
            </Button>
          )}
          {data?.before && (
            <Button
              onClick={() => {
                if (data?.before) setCursors([...cursors, data.before]);
              }}
            >
              Ältere
            </Button>
          )}
        </div>
      )}
    </>
  );
}
