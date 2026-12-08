import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import type { OpInput, OpOutput } from "@zack/core";
import { useState } from "react";
import { AutonomyLabel } from "../agents/Autonomy";
import { op, opKey, opQuery } from "../lib/api";
import { openSettings } from "../settings/Settings";
import { useMe } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";
import { KeyReviewCard } from "./KeyReview";
import type { InboxItem } from "./model";

type Request = OpOutput<"request.list">["requests"][number];

const date = new Intl.DateTimeFormat("de-DE", {
  dateStyle: "short",
  timeStyle: "short",
  timeZone: "Europe/Berlin",
});
const fullDate = (at: string) => date.format(new Date(at));

function useReply(id: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (input: Omit<OpInput<"request.answer">, "id" | "credential">) =>
      op("request.answer", { id, ...input }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["op"] }),
  });
}

function KeyOutcome({ batch }: { batch: string }) {
  const { data } = useQuery(opQuery("key.status", { id: batch }));
  return data ? <p>{data.summary}</p> : null;
}

function ApprovalReply({ row }: { row: Request }) {
  const reply = useReply(row.id);
  const review = row.approval?.review;
  const [selected, setSelected] = useState<string[]>(review?.keys ?? []);
  if (!row.approval?.payload)
    return <p>Bitte lass die Freigabe erneut anfragen.</p>;
  if (row.state === "fallback")
    return <p>Freigabe abgelaufen. Der Schritt bleibt angehalten.</p>;
  return (
    <div className="grid gap-2">
      {review && (
        <fieldset>
          <legend>Für das Programm freigeben</legend>
          {review.keys.map((name) => (
            <label key={name} className="flex items-center gap-2">
              <input
                type="checkbox"
                checked={selected.includes(name)}
                onChange={(event) => {
                  const checked = event.currentTarget.checked;
                  setSelected((current) =>
                    checked
                      ? [...current, name]
                      : current.filter((n) => n !== name),
                  );
                }}
              />
              {name}
            </label>
          ))}
        </fieldset>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          className="min-h-10"
          variant="primary"
          disabled={reply.isPending || (!!review && !selected.length)}
          onClick={() =>
            reply.mutate({
              verdict: "yes",
              ...(review ? { approvedKeys: selected } : {}),
            })
          }
        >
          Ja, freigeben
        </Button>
        <Button
          className="min-h-10"
          variant="danger"
          disabled={reply.isPending}
          onClick={() => reply.mutate({ verdict: "no" })}
        >
          Nein
        </Button>
      </div>
      <form
        className="flex flex-wrap gap-2"
        action={(fields) => {
          const note = String(fields.get("note") ?? "").trim();
          if (note) reply.mutate({ verdict: "change", reply: note });
        }}
      >
        <Input
          name="note"
          aria-label="Was soll sich ändern?"
          placeholder="Was soll sich ändern?"
          maxLength={240}
          required
          className="min-w-0 flex-1 text-base"
        />
        <Button className="min-h-10" type="submit" disabled={reply.isPending}>
          Ändern
        </Button>
      </form>
      {reply.isError && (
        <p role="alert">Freigabe konnte nicht gespeichert werden.</p>
      )}
    </div>
  );
}

function ClarificationReply({
  id,
  questions,
}: {
  id: string;
  questions: NonNullable<Request["clarify"]>;
}) {
  const reply = useReply(id);
  return (
    <form
      className="grid gap-3"
      action={(fields) => {
        const selections = questions.map((_, index) =>
          String(fields.get(`choice-${index}`) ?? ""),
        );
        if (selections.every(Boolean)) reply.mutate({ selections });
      }}
    >
      {questions.map((item, index) => (
        <fieldset key={item.question} className="grid gap-1">
          <legend className="font-semibold">{item.question}</legend>
          {item.options.map((choice) => (
            <label
              key={choice}
              className="flex min-h-10 items-center gap-2 rounded-xl bg-fill-1 px-3 py-1"
            >
              <input
                type="radio"
                name={`choice-${index}`}
                value={choice}
                required
              />
              {choice}
              {choice === item.recommended && " · Empfohlen"}
            </label>
          ))}
        </fieldset>
      ))}
      <Button
        className="min-h-10"
        type="submit"
        variant="primary"
        disabled={reply.isPending}
      >
        Antworten speichern
      </Button>
      {reply.isError && (
        <p role="alert">Antworten konnten nicht gespeichert werden.</p>
      )}
    </form>
  );
}

function HandoffReview({ row }: { row: Request }) {
  const me = useMe();
  const client = useQueryClient();
  const review = useMutation({
    mutationFn: (decision: "once" | "deny") =>
      op("request.decide", { id: row.id, decision }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["op"] }),
  });
  if (row.state === "fallback")
    return <p>Frist abgelaufen · {row.question.fallback}</p>;
  if (row.decision) return <p>Erlaubt · wartet auf @{row.to}</p>;
  if ((row.reviewerId ?? row.ownerId) !== me.id)
    return <p>Wartet auf Freigabe für @{row.to}.</p>;
  return (
    <div className="flex flex-wrap gap-2">
      <Button
        className="min-h-10"
        variant="primary"
        disabled={review.isPending}
        onClick={() => review.mutate("once")}
      >
        Einmal erlauben
      </Button>
      <Button
        className="min-h-10"
        variant="danger"
        disabled={review.isPending}
        onClick={() => review.mutate("deny")}
      >
        Ablehnen
      </Button>
      {review.isError && (
        <p role="alert">Freigabe konnte nicht gespeichert werden.</p>
      )}
    </div>
  );
}

function CredentialReply({ id, disabled }: { id: string; disabled: boolean }) {
  const client = useQueryClient();
  const [status, setStatus] = useState<"idle" | "sending" | "failed">("idle");
  return (
    <details>
      <summary className="cursor-pointer text-meta text-text-2">
        Zugangsdaten übergeben
      </summary>
      <form
        className="mt-2 flex flex-wrap gap-2"
        action={async (fields) => {
          const credential = fields.get("credential");
          if (typeof credential !== "string" || !credential) return;
          // Submit directly so the raw value never lives in React Query's mutation cache.
          setStatus("sending");
          try {
            await op("request.answer", { id, credential });
            await client.invalidateQueries({ queryKey: ["op"] });
            setStatus("idle");
          } catch {
            setStatus("failed");
          }
        }}
      >
        <Input
          type="password"
          name="credential"
          aria-label="Zugangsdaten"
          autoComplete="off"
          required
          maxLength={8192}
          className="min-w-0 flex-1 text-base"
        />
        <Button
          type="submit"
          className="min-h-10"
          disabled={disabled || status === "sending"}
        >
          Privat senden
        </Button>
      </form>
      {status === "failed" && (
        <p role="alert">Zugangsdaten konnten nicht gesendet werden.</p>
      )}
    </details>
  );
}

function ConfirmReply({
  id,
  label,
}: {
  id: string;
  label: "Erledigt" | "Gesehen";
}) {
  const reply = useReply(id);
  return (
    <div>
      <Button
        className="min-h-10"
        variant="primary"
        disabled={reply.isPending}
        onClick={() => reply.mutate({ reply: label })}
      >
        {label}
      </Button>
      {reply.isError && (
        <p role="alert">Bestätigung konnte nicht gespeichert werden.</p>
      )}
    </div>
  );
}

function QuestionReply({ row }: { row: Request }) {
  const answer = useReply(row.id);
  const question = row.question;
  if (row.prompt && (!row.prompt.interactive || row.state === "fallback")) {
    return (
      <>
        <p>Bitte antworte im Terminal.</p>
        {!row.prompt.interactive && row.state === "pending" && (
          <ConfirmReply id={row.id} label="Gesehen" />
        )}
      </>
    );
  }
  return (
    <>
      <p className="text-meta text-text-2">
        {row.state === "fallback"
          ? `Ersatz angewendet · ${question.fallback} Du kannst noch antworten.`
          : `Ohne Antwort bis ${fullDate(row.deadline)} · ${question.fallback}`}
      </p>
      <div className="grid gap-2">
        {question.options.map((option) => (
          <Button
            key={option}
            variant={option === question.recommended ? "primary" : "secondary"}
            className="h-auto min-h-10 justify-start whitespace-normal py-2 text-left"
            disabled={answer.isPending}
            onClick={() => answer.mutate({ reply: option })}
          >
            {option}
            {option === question.recommended && " · Empfohlen"}
          </Button>
        ))}
      </div>
      {question.reason && (
        <p className="text-meta text-text-2">{question.reason}</p>
      )}
      <form
        className="flex flex-wrap gap-2"
        action={(fields) => {
          const reply = String(fields.get("reply") ?? "").trim();
          if (reply) answer.mutate({ reply });
        }}
      >
        <Input
          name="reply"
          aria-label="Eigene Antwort"
          placeholder="Eigene Antwort"
          required
          maxLength={240}
          className="min-w-0 flex-1 text-base"
        />
        <Button type="submit" className="min-h-10" disabled={answer.isPending}>
          Senden
        </Button>
      </form>
      {!row.prompt && (
        <CredentialReply id={row.id} disabled={answer.isPending} />
      )}
      {answer.isError && (
        <p role="alert" className="text-glut">
          Antwort fehlgeschlagen. Prüfe den Text und versuche es erneut.
        </p>
      )}
    </>
  );
}

const verdictLabels = {
  yes: "Freigegeben",
  change: "Änderung erbeten",
  no: "Abgelehnt",
};

function RequestResponse({ row }: { row: Request }) {
  if (row.state === "answered")
    return (
      <div>
        {row.closedAt && <p>Geschlossen · Aufgabe im Papierkorb</p>}
        {row.stoppedAt && <p>Übergabe gestoppt oder Lieferung gesperrt.</p>}
        {row.verdict && <p>{verdictLabels[row.verdict]}</p>}
        {row.answer && <p>Antwort · {row.answer}</p>}
        {row.clarify?.map((item, index) => (
          <p key={item.question}>
            {item.question} · {row.selections?.[index]}
          </p>
        ))}
        {row.evidence && <p>Beleg · {row.evidence}</p>}
        {row.credentialRef && (
          <p>
            Zugangsdaten · <code>{row.credentialRef}</code>
          </p>
        )}
        {row.answeredAt && (
          <p className="text-meta text-text-2">{fullDate(row.answeredAt)}</p>
        )}
      </div>
    );
  if (row.approval) return <ApprovalReply row={row} />;
  if (row.action) return <ConfirmReply id={row.id} label="Erledigt" />;
  if (row.clarify)
    return <ClarificationReply id={row.id} questions={row.clarify} />;
  if (row.handoff && row.to) return <HandoffReview row={row} />;
  return <QuestionReply row={row} />;
}

function RequestCard({ row, first }: { row: Request; first: boolean }) {
  const openTask = useOpenTask();
  const me = useMe();
  const task = row.task;
  const question = row.question;
  const review = row.approval?.review;
  if (review?.card)
    return (
      <KeyReviewCard
        row={row}
        review={{ ...review, card: review.card }}
        first={first}
      />
    );
  return (
    <article className="glass-tile my-3 grid gap-3 rounded-[22px] p-4 wrap-anywhere">
      <div className="flex flex-wrap items-center justify-between gap-2 text-meta text-text-2">
        <span>
          {/* A note Zack leaves for me names no sender. */}
          {row.from === me.handle ? "" : `@${row.from} · `}
          {fullDate(row.createdAt)}
        </span>
        {task !== null && (
          <Button size="sm" onClick={() => openTask(task)}>
            Z-{task}
          </Button>
        )}
      </div>
      <h2 className="text-panel font-semibold">
        {row.approval
          ? (row.approval.payload?.target ?? "Freigabe")
          : question.question}
      </h2>
      <div className="grid gap-1 text-text-2">
        {!row.approval && question.activity && <p>{question.activity}</p>}
        {row.action && question.reason && (
          <p className="text-meta">{question.reason}</p>
        )}
        {!row.approval && question.blocker && <p>{question.blocker}</p>}
      </div>
      {row.handoff && (
        <div className="text-meta text-text-2">
          {row.to && (
            <p>
              @{row.from} → @{row.to}
            </p>
          )}
          {row.handoff.capability && (
            <p>Fähigkeit · {row.handoff.capability}</p>
          )}
          <p>Fertig, wenn · {row.handoff.evidenceNeeded}</p>
          <p>
            Ergebnis ·{" "}
            {row.handoff.form === "credential" ? "Zugangsdaten" : "Text"}
          </p>
        </div>
      )}
      {row.prompt && (
        <p className="text-meta text-text-2">
          {row.prompt.harness} · {row.prompt.machine}
          <br />
          {row.prompt.cwd}
          <br />
          Sitzung {row.prompt.session}
        </p>
      )}
      {row.approval?.payload && (
        <dl className="grid gap-1">
          <dt className="font-semibold">Art der Aktion</dt>
          <dd>
            {
              {
                "move-money": "Geld bewegen",
                "send-external": "Extern senden",
                delete: "Löschen",
                other: "Sonstige Aktion",
                "run-task": "Aufgabe per Runner starten",
              }[row.approval.payload.kind]
            }
          </dd>
          {row.approval.payload.values.map(({ name, value }) => (
            <div key={name}>
              <dt className="font-semibold">{name}</dt>
              <dd className="whitespace-pre-wrap">{JSON.stringify(value)}</dd>
            </div>
          ))}
        </dl>
      )}
      <RequestResponse row={row} />
    </article>
  );
}

function AreaReviewCard({ id }: { id: string }) {
  const client = useQueryClient();
  const dismiss = useMutation({
    mutationFn: () => op("inbox.clear", { id }),
    onSuccess: () =>
      client.invalidateQueries({ queryKey: opKey("inbox.list") }),
  });
  return (
    <section
      aria-labelledby="area-review"
      className="glass-tile mb-4 rounded-[18px] p-5"
    >
      <h2 id="area-review" className="text-title font-semibold">
        Bereiche prüfen
      </h2>
      <p className="mt-1 text-body text-text-2">
        Wir empfehlen Zeit, Wiki, Ideen und Agent-Ausführung. Die übrigen
        Bereiche kannst du in den Einstellungen ausschalten.
      </p>
      <div className="mt-3 flex gap-2">
        <Button variant="primary" onClick={openSettings}>
          Einstellungen öffnen
        </Button>
        <Button
          variant="ghost"
          disabled={dismiss.isPending}
          onClick={() => dismiss.mutate()}
        >
          Erledigt
        </Button>
      </div>
      {dismiss.isError && (
        <p role="alert">Die Karte konnte nicht geschlossen werden.</p>
      )}
    </section>
  );
}

export function RequestCards({
  items,
  selected,
}: {
  items: InboxItem[];
  selected?: string;
}) {
  const query = useQuery({
    ...opQuery(
      "request.list",
      selected ? { id: selected } : { open: true, limit: 50 },
    ),
    enabled: !!selected || items.some((item) => item.requestId),
    refetchInterval: 30_000,
  });
  const unread = new Set(items.map((item) => item.requestId));
  const rows = (query.data?.requests ?? []).filter(
    (row) => row.id === selected || unread.has(row.id),
  );
  const review = items.find((item) => item.reviewAreas);
  return (
    <>
      {review && <AreaReviewCard id={review.id} />}
      {selected && query.isSuccess && !rows.length && (
        <p className="my-4 text-text-2">Anfrage nicht verfügbar.</p>
      )}
      {rows.map((row) => (
        <RequestCard
          key={row.id}
          row={row}
          first={row === rows.find((r) => r.approval?.review?.card)}
        />
      ))}
    </>
  );
}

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
            {row.approval?.review && (
              <KeyOutcome batch={row.approval.review.batch} />
            )}
            {row.approval?.review && row.selections && (
              <p>Ausgewählt: {row.selections.join(", ") || "keine"}</p>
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
          const status = row.stoppedAt
            ? "Gestoppt"
            : row.state === "fallback"
              ? "Frist abgelaufen"
              : row.state === "answered"
                ? "Abgeschlossen"
                : row.to
                  ? "In Übergabe"
                  : "Wartet auf passenden Agent";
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
