import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import type { OpOutput } from "@zack/core";
import { op, opQuery } from "../lib/api";
import { useOpenTask } from "../shell/shell-state";
import { Input } from "../ui/Input";
import { Button } from "../ui/Button";
import type { InboxItem } from "./model";

type Request = OpOutput<"request.list">[number];

const date = new Intl.DateTimeFormat("de-DE", {
  dateStyle: "short", timeStyle: "short", timeZone: "Europe/Berlin",
});
const fullDate = (at: string) => date.format(new Date(at));

function RequestCard({ row }: { row: Request }) {
  const client = useQueryClient();
  const openTask = useOpenTask();
  const [privateStatus, setPrivateStatus] = useState<"idle" | "sending" | "failed">("idle");
  const task = row.task;
  const needsDecision = !!row.handoff && !!row.to;
  const busy = privateStatus === "sending";
  const refresh = () => client.invalidateQueries({ queryKey: ["op"] });
  const answer = useMutation({
    mutationFn: (reply: string) => op("request.answer", { id: row.id, reply }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["op"] }),
  });
  const review = useMutation({
    mutationFn: (decision: "once" | "always" | "deny") => op("request.decide", { id: row.id, decision }),
    onSuccess: refresh,
  });
  const special = useMutation({
    mutationFn: (input: Omit<import("@zack/core").OpInput<"request.answer">, "id">) => op("request.answer", { id: row.id, ...input }),
    onSuccess: refresh,
  });
  const question = row.question;
  return (
    <article className="glass-tile my-3 grid gap-3 rounded-[22px] p-4 wrap-anywhere">
      <div className="flex flex-wrap items-center justify-between gap-2 text-meta text-text-2">
        <span>@{row.from} · {fullDate(row.createdAt)}</span>
        {task !== null && <Button size="sm" onClick={() => openTask(task)}>Z-{task}</Button>}
      </div>
      <h2 className="text-panel font-semibold">{question.question}</h2>
      <div className="grid gap-1 text-text-2">
        <p>{question.activity}</p>
        <p>{question.blocker}</p>
      </div>
      {row.handoff && (
        <div className="text-meta text-text-2">
          {row.to && <p>@{row.from} → @{row.to}</p>}
          {row.handoff.capability && <p>Fähigkeit · {row.handoff.capability}</p>}
          <p>Fertig, wenn · {row.handoff.evidenceNeeded}</p>
          <p>Ergebnis · {row.handoff.form === "credential" ? "Zugangsdaten" : "Text"}</p>
        </div>
      )}
      {row.prompt && (
        <p className="text-meta text-text-2">
          {row.prompt.harness} · {row.prompt.machine}<br />
          {row.prompt.cwd}<br />
          Sitzung {row.prompt.session}
        </p>
      )}
      {row.approval && (
        <div className="grid gap-1">
          <p>Zur Prüfung · {row.approval.evidence}</p>
          {row.approval.file && <a className="underline" href={`/api/v1/files/${row.approval.file}`}>Beleg öffnen</a>}
        </div>
      )}
      {row.state === "answered" ? (
        <div>
          {row.verdict && <p>{({ yes: "Freigegeben", change: "Änderung erbeten", no: "Abgelehnt" })[row.verdict]}</p>}
          {row.answer && <p>Antwort · {row.answer}</p>}
          {row.clarify?.map((item, index) => <p key={item.question}>{item.question} · {row.selections?.[index]}</p>)}
          {row.evidence && <p>Beleg · {row.evidence}</p>}
          {row.credentialRef && <p>Zugangsdaten · <code>{row.credentialRef}</code></p>}
          {row.answeredAt && <p className="text-meta text-text-2">{fullDate(row.answeredAt)}</p>}
        </div>
      ) : row.approval ? (
        row.state === "fallback" ? <p>Freigabe abgelaufen. Der Schritt bleibt angehalten.</p> : (
          <div className="grid gap-2">
            <div className="flex flex-wrap gap-2">
              <Button className="min-h-10" variant="primary" disabled={special.isPending} onClick={() => special.mutate({ verdict: "yes" })}>Ja, freigeben</Button>
              <Button className="min-h-10" variant="danger" disabled={special.isPending} onClick={() => special.mutate({ verdict: "no" })}>Nein</Button>
            </div>
            <form className="flex flex-wrap gap-2" onSubmit={(event) => {
              event.preventDefault();
              const reply = String(new FormData(event.currentTarget).get("note") ?? "").trim();
              if (reply) special.mutate({ verdict: "change", reply });
            }}>
              <Input name="note" aria-label="Was soll sich ändern?" placeholder="Was soll sich ändern?" maxLength={240} required className="min-w-0 flex-1 text-base" />
              <Button className="min-h-10" type="submit" disabled={special.isPending}>Ändern</Button>
            </form>
            {special.isError && <p role="alert">Freigabe konnte nicht gespeichert werden.</p>}
          </div>
        )
      ) : row.action ? (
        <div>
          <Button className="min-h-10" variant="primary" disabled={special.isPending} onClick={() => special.mutate({ reply: "Erledigt" })}>Erledigt</Button>
          {special.isError && <p role="alert">Bestätigung konnte nicht gespeichert werden.</p>}
        </div>
      ) : row.clarify ? (
        <form className="grid gap-3" onSubmit={(event) => {
          event.preventDefault();
          const fields = new FormData(event.currentTarget);
          const selections = row.clarify?.map((_, index) => String(fields.get(`choice-${index}`) ?? ""));
          if (selections?.every(Boolean)) special.mutate({ selections });
        }}>
          {row.clarify.map((item, index) => (
            <fieldset key={item.question} className="grid gap-1">
              <legend className="font-semibold">{item.question}</legend>
              {item.options.map((choice) => (
                <label key={choice} className="flex min-h-10 items-center gap-2 rounded-xl bg-fill-1 px-3 py-1">
                  <input type="radio" name={`choice-${index}`} value={choice} required />
                  {choice}{choice === item.recommended && " · Empfohlen"}
                </label>
              ))}
            </fieldset>
          ))}
          <Button className="min-h-10" type="submit" variant="primary" disabled={special.isPending}>Antworten speichern</Button>
          {special.isError && <p role="alert">Antworten konnten nicht gespeichert werden.</p>}
        </form>
      ) : needsDecision ? (
        row.state === "fallback" ? <p>Frist abgelaufen · {question.fallback}</p>
        : row.decision ? <p>Erlaubt · wartet auf @{row.to}</p>
        : (
          <div className="flex flex-wrap gap-2">
            <Button className="min-h-10" variant="primary" disabled={review.isPending} onClick={() => review.mutate("once")}>Einmal erlauben</Button>
            {row.handoff?.capability && <Button className="min-h-10" disabled={review.isPending} onClick={() => review.mutate("always")}>Für diese Art immer erlauben</Button>}
            <Button className="min-h-10" variant="danger" disabled={review.isPending} onClick={() => review.mutate("deny")}>Ablehnen</Button>
            {review.isError && <p role="alert">Freigabe konnte nicht gespeichert werden.</p>}
          </div>
        )
      ) : row.prompt && (!row.prompt.interactive || row.state === "fallback") ? (
        <>
          <p>Bitte antworte im Terminal.</p>
          {!row.prompt.interactive && row.state === "pending" && (
            <Button disabled={answer.isPending || busy} onClick={() => answer.mutate("Gesehen")}>Gesehen</Button>
          )}
        </>
      ) : (
        <>
          <p className="text-meta text-text-2">
            {row.state === "fallback"
              ? `Ersatz angewendet · ${question.fallback} Du kannst noch antworten.`
              : `Ohne Antwort bis ${fullDate(row.deadline)} · ${question.fallback}`}
          </p>
          <div className="grid gap-2">
            {question.options.map((option) => (
              <Button key={option} variant={option === question.recommended ? "primary" : "secondary"}
                className="h-auto min-h-10 justify-start whitespace-normal py-2 text-left"
                disabled={answer.isPending || busy} onClick={() => answer.mutate(option)}>
                {option}{option === question.recommended && " · Empfohlen"}
              </Button>
            ))}
          </div>
          {question.reason && <p className="text-meta text-text-2">{question.reason}</p>}
          <form className="flex flex-wrap gap-2" onSubmit={(event) => {
            event.preventDefault();
            const value = new FormData(event.currentTarget).get("reply");
            if (typeof value === "string" && value.trim()) answer.mutate(value);
          }}>
            <input name="reply" aria-label="Eigene Antwort" placeholder="Eigene Antwort" required maxLength={240}
              className="well min-h-10 min-w-0 flex-1 rounded-xl px-3 text-base" />
            <Button type="submit" className="min-h-10" disabled={answer.isPending || busy}>Senden</Button>
          </form>
          {!row.prompt && <details>
            <summary className="cursor-pointer text-meta text-text-2">Zugangsdaten übergeben</summary>
            <form className="mt-2 flex flex-wrap gap-2" onSubmit={async (event) => {
              event.preventDefault();
              const form = event.currentTarget;
              const credential = new FormData(form).get("credential");
              if (busy || typeof credential !== "string" || !credential) return;
              setPrivateStatus("sending");
              try {
                await op("request.answer", { id: row.id, credential });
                form.reset();
                setPrivateStatus("idle");
                await refresh();
              } catch {
                setPrivateStatus("failed");
              }
            }}>
              <Input type="password" name="credential" aria-label="Zugangsdaten" autoComplete="off" required maxLength={8192} className="min-w-0 flex-1 text-base" />
              <Button type="submit" className="min-h-10" disabled={busy || answer.isPending}>Privat senden</Button>
            </form>
            {privateStatus === "failed" && <p role="alert">Zugangsdaten konnten nicht gesendet werden.</p>}
          </details>}
          {answer.isError && <p role="alert" className="text-glut">Antwort fehlgeschlagen. Prüfe den Text und versuche es erneut.</p>}
        </>
      )}
    </article>
  );
}

export function RequestCards({ items, selected }: { items: InboxItem[]; selected?: string }) {
  const query = useQuery({
    ...opQuery("request.list", selected ? { id: selected } : { open: true }),
    enabled: !!selected || items.some((item) => item.requestId),
    refetchInterval: 30_000,
  });
  const unread = new Set(items.map((item) => item.requestId));
  const rows = (query.data ?? []).filter((row) => row.id === selected || unread.has(row.id));
  return rows.map((row) => <RequestCard key={row.id} row={row} />);
}

export function RequestLog({ task }: { task?: number }) {
  const { data = [] } = useQuery(opQuery("request.list", task === undefined ? { open: true } : { task }));
  if (!data.length) return task === undefined ? <p className="text-text-2">Keine offenen Anfragen.</p> : null;
  return (
    <section className="grid gap-2">
      {task !== undefined && <h3 className="font-semibold">Anfragen</h3>}
      <ul className="grid gap-2">
        {data.map((row) => (
          <li key={row.id} className="glass-tile rounded-[14px] p-3 wrap-anywhere">
            <Link to="/inbox" search={{ r: row.id }} className="font-semibold">{row.question.question}</Link>
            <p className="text-meta text-text-2">
              @{row.from} · {row.to ? `@${row.to}` : "An dich"} · {fullDate(row.createdAt)}
              {row.state === "fallback" ? " · Frist abgelaufen" : row.state === "pending" && !row.decision ? " · Wartet" : ""}
            </p>
            {row.answer && <p>{row.answer}</p>}
            {row.evidence && <p className="text-meta text-text-2">Beleg · {row.evidence}</p>}
          </li>
        ))}
      </ul>
    </section>
  );
}
