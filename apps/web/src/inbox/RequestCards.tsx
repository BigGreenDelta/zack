import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { AutonomyLabel } from "../agents/Autonomy";
import { op, opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { Button } from "../ui/Button";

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
  const rows = data?.requests ?? [];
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
  const client = useQueryClient();
  const [cursors, setCursors] = useState<string[]>([]);
  const before = cursors.at(-1);
  const { data, isPending, isError } = useQuery(
    opQuery("request.list", { handoffs: true, limit: 15, before }),
  );
  const stop = useMutation({
    mutationFn: (id: string) => op("request.stop", { id }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["op"] }),
  });
  if (isPending)
    return <p className="text-text-2">Übergaben werden geladen.</p>;
  if (isError)
    return <p role="alert">Übergaben konnten nicht geladen werden.</p>;
  return (
    <>
      {!data.requests.length && <p className="text-text-2">Keine Übergaben.</p>}
      <ul className="grid gap-2">
        {data.requests.map((row) => {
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
              <Link
                to="/inbox"
                search={{ r: row.id }}
                className="font-semibold"
              >
                {row.question.question}
              </Link>
              <p className="text-meta text-text-2">
                @{row.from}
                {row.to ? ` → @${row.to}` : ""} · {status} ·{" "}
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
              {row.answer && <p>{row.answer}</p>}
              {row.evidence && (
                <p className="text-meta text-text-2">{row.evidence}</p>
              )}
              {canStop && (
                <Button
                  className="min-h-10 justify-self-start"
                  disabled={stop.isPending}
                  onClick={() => stop.mutate(row.id)}
                >
                  {row.state === "pending" ? "Stoppen" : "Lieferung sperren"}
                </Button>
              )}
              {stop.isError && stop.variables === row.id && (
                <p role="alert">Übergabe konnte nicht gestoppt werden.</p>
              )}
            </li>
          );
        })}
      </ul>
      {(before || data.before) && (
        <div className="flex gap-2">
          {before && (
            <Button onClick={() => setCursors(cursors.slice(0, -1))}>
              Neuere
            </Button>
          )}
          {data.before && (
            <Button
              onClick={() => {
                if (data.before) setCursors([...cursors, data.before]);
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
