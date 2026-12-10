import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import type { OpOutput } from "@zack/core";
import { takenOver } from "@zack/core/inbox-cards";
import { renderRequestCopy, requestOptionLabel } from "@zack/core/inbox-copy";
import { fieldLimits } from "@zack/core/text-limits";
import { formatDate, type Language, type Translate } from "@zack/i18n";
import { useEffect, useState } from "react";
import { useLanguage, useT } from "../../i18n";
import { errorText, op, opKey, opQuery } from "../../lib/api";
import { useActors, useMe } from "../../shell/data";
import { useOpenTask } from "../../shell/shell-state";
import { useTaskActions } from "../../tasks/actions";
import { taskId } from "../../tasks/model";
import { toast } from "../../ui/Toast";
import type { Card, CardEnv, CardOption, CardType } from "../contract";
import { deliveryLine } from "../delivery";
import { useKeyReviewCard } from "../KeyReview";
import type { InboxItem } from "../model";
import { TaskDetail } from "../TaskDetail";
import { useSelection } from "../useSelection";

/**
 * What agents ask of a person: questions, approvals ("Freigabe"), short
 * takeovers, clarifications, handoff reviews and harness prompts. The rows of
 * `inbox.list` only point at a request; the request itself comes from
 * `request.list`. An approval shows exactly what is approved, from the record
 * the approval is bound to. All German text of these cards is in this file.
 */

type Request = OpOutput<"request.list">["requests"][number];

const text = {
  eyebrow: {
    ask: "Frage an dich",
    approval: "Freigabe",
    action: "Kurz übernehmen",
    clarify: "Auftrag klären",
    handoff: "Übergabe prüfen",
    prompt: "Sitzung wartet",
    settled: "Anfrage",
  },
  yes: ["Freigeben", "Ja"],
  no: ["Nein", undefined],
  change: {
    label: "Ändern",
    placeholder: "Was soll sich ändern?",
  },
  reply: { label: "Senden", placeholder: "Etwas anderes …" },
  secret: { label: "Zugangsdaten übergeben", placeholder: "Wert einfügen" },
  done: "Erledigt",
  seen: "Gesehen",
  once: ["Einmal erlauben", undefined],
  deny: ["Ablehnen", undefined],
  recommended: "Empfohlen",
  undo: {
    approved: "Freigegeben",
    denied: "Abgelehnt",
    change: "Änderung erbeten",
    done: "Erledigt",
    seen: "Gesehen",
  },
  facts: { kind: "Art der Aktion", target: "Ziel" },
  kinds: {
    "move-money": "Geld bewegen",
    "send-external": "Extern senden",
    delete: "Löschen",
    other: "Sonstige Aktion",
    "run-task": "Aufgabe per Runner starten",
  },
  why: {
    ask: (who: string, meanwhile?: string) =>
      `${who} wartet auf deine Antwort.${meanwhile ? ` Währenddessen: ${meanwhile}` : ""}`,
    approval: (who: string) =>
      `${who} will einen Schritt tun, der sich nicht zurücknehmen lässt, und wartet auf dich.`,
    action: (who: string) => `${who} braucht kurz deine Hände.`,
    clarify: (who: string) =>
      `${who} braucht eine Entscheidung, bevor es weitergeht.`,
    handoff: (who: string) => `${who} übergibt dir diese Aufgabe zur Prüfung.`,
    prompt: (who: string) =>
      `${who}: eine Sitzung läuft. Nichts wartet auf dich.`,
  },
  detail: {
    why: "Warum du das siehst",
    current: "Die Frage jetzt",
    question: "Die Frage",
    reason: "Warum gefragt",
    blocker: "Was blockiert ist",
    activity: "Was der Agent währenddessen tut",
    fallback: "Ohne Antwort",
    deadline: "Bis",
    task: "Aufgabe",
  },
  loading: "Die Anfrage wird geladen …",
  loadFailed: "Die Anfrage konnte nicht geladen werden.",
  retry: "Erneut laden",
  destination: {
    slot: (slot: string) => `Die Zugangsdaten gehen nur an: ${slot}`,
    private: (from: string) =>
      `Der Wert wird verschlüsselt für @${from} hinterlegt. @${from} holt ihn einmal innerhalb einer Stunde ab, danach ist er weg.`,
  },
  noPayload: "Bitte lass die Freigabe erneut anfragen.",
  expiredApproval: "Freigabe abgelaufen. Der Schritt bleibt angehalten.",
  expiredHandoff: (fallback: string) => `Frist abgelaufen · ${fallback}`,
  allowed: (to: string | null) => `Erlaubt · wartet auf @${to}`,
  waitingFor: (to: string | null) => `Wartet auf Freigabe für @${to}.`,
  terminal: "Bitte antworte im Terminal.",
  fallbackApplied: (fallback: string) =>
    `Ersatz angewendet · ${fallback} Du kannst noch antworten.`,
  until: (at: string, fallback: string) =>
    `Ohne Antwort bis ${at} · ${fallback}`,
  stepOf: (step: number, of: number) => `Frage ${step} von ${of}`,
  verdicts: { yes: "Freigegeben", change: "Änderung erbeten", no: "Abgelehnt" },
  settled: {
    closed: "Geschlossen · Aufgabe im Papierkorb",
    stopped: "Übergabe gestoppt oder Lieferung gesperrt.",
    answer: "Antwort",
    evidence: "Beleg",
    credential: "Zugangsdaten",
    close: "Zurück zum Stapel",
  },
  from: "@",
};

const date = new Intl.DateTimeFormat("de-DE", {
  dateStyle: "short",
  timeStyle: "short",
  timeZone: "Europe/Berlin",
});
const fullDate = (at: string) => date.format(new Date(at));

function groupKey(item: InboxItem) {
  return item.requestId ? item.card : null;
}

function handoffLines(row: Request) {
  if (!row.handoff) return [];
  return [
    row.to ? `@${row.from} → @${row.to}` : "",
    row.handoff.capability ? `Fähigkeit · ${row.handoff.capability}` : "",
    `Fertig, wenn · ${row.handoff.evidenceNeeded}`,
    `Ergebnis · ${row.handoff.form === "credential" ? "Zugangsdaten" : "Text"}`,
  ].filter(Boolean);
}

function promptLines(row: Request) {
  const prompt = row.prompt;
  if (!prompt) return [];
  return [
    `${prompt.harness} · ${prompt.machine}`,
    prompt.cwd,
    `Sitzung ${prompt.session}`,
  ];
}

/** A released key request: the keys the answer granted, and those that went on to their collection's owner. */
function keyLines(row: Request, t: Translate) {
  if (!row.keyOutcome) return [];
  const { released, waiting } = row.keyOutcome;
  return [
    released.length
      ? t("inboxWaiting.keys", { keys: released.join(", ") })
      : "",
    ...waiting.map(({ handle, keys }) =>
      t("inboxWaiting.keysWaiting", { handle, keys: keys.join(", ") }),
    ),
  ];
}

/** Who answered, when and through which door, in the viewer's language. */
function answeredLine(row: Request, t: Translate, language: Language) {
  const at = (value: string) =>
    formatDate(language, value, {
      dateStyle: "short",
      timeStyle: "short",
      timeZone: "Europe/Berlin",
    });
  if (row.answeredAt) {
    const when = row.answeredBy
      ? t("inboxWaiting.answeredBy", {
          who: row.answeredBy,
          at: at(row.answeredAt),
        })
      : t("inboxWaiting.answered", { at: at(row.answeredAt) });
    return row.answeredVia
      ? `${when} · ${t("inboxWaiting.door", { door: row.answeredVia })}`
      : when;
  }
  return row.state === "fallback"
    ? t("inboxWaiting.noAnswer", {
        at: at(row.deadline),
        fallback: row.question.fallback,
      })
    : "";
}

/**
 * A link to a request that waits but has no row among the loaded ones (past
 * the listing's limit, or never in this Inbox): the row its ordinary card is
 * drawn from, so it is answered right there. Only one that asks this viewer
 * (the server's `asksYou`); one they only read, or one that ended, draws the
 * read-only card.
 */
export function linkedRow(
  focusId: string | undefined,
  rows: readonly InboxItem[],
  row: Request | undefined,
) {
  if (
    !focusId ||
    !row?.asksYou ||
    rows.some((item) => item.requestId === focusId)
  )
    return undefined;
  return {
    id: `link:${focusId}`,
    kind: "request",
    requestId: focusId,
    card: `request:${focusId}`,
    role: "blocker",
    createdAt: row.createdAt,
    title: row.question.question,
  } as InboxItem;
}

/**
 * The key of a row's card. A link to a request that does not ask this viewer
 * (the server's `asksYou`) opens the read-only card under the request's key,
 * also while a row of it is still in the Inbox: that row keeps its ordinary
 * card under Notiert, under a key of its own.
 */
export function rowCardKey(
  item: InboxItem,
  focusId: string | undefined,
  row: Request | undefined,
) {
  return focusId && item.requestId === focusId && row?.asksYou === false
    ? `noted:${item.card}`
    : item.card;
}

/**
 * A card waits only if the viewer can do something on it the server accepts.
 * A request card that does not wait (its row's role, or the request read
 * since says `asksYou: false`) has one action, "Gesehen" (`seen`): nothing
 * on it is sent to the request, also not by "Alle abhaken" or a key. Its rows
 * count as records at once, before the Inbox is read again.
 */
export function asRecord(card: Card, seen: CardOption): Card {
  return {
    ...card,
    waiting: undefined,
    question: false,
    selection: undefined,
    replies: undefined,
    back: undefined,
    options: [seen],
    items: card.items.map((item) => ({ ...item, role: "record" as const })),
  };
}

function settledLines(row: Request, t: Translate, language: Language) {
  return [
    row.closedAt ? text.settled.closed : "",
    row.question.withdrawal
      ? `Zurückgezogen von @${row.question.withdrawal.by} · ${row.question.withdrawal.reason}`
      : row.stoppedAt
        ? text.settled.stopped
        : "",
    row.verdict ? text.verdicts[row.verdict] : "",
    ...keyLines(row, t),
    row.question.multiple
      ? row.selections?.join(" · ")
      : row.answer
        ? `${text.settled.answer} · ${row.answer}`
        : "",
    ...(row.clarify ?? []).map(
      (item, index) => `${item.question} · ${row.selections?.[index]}`,
    ),
    row.evidence ? `${text.settled.evidence} · ${row.evidence}` : "",
    row.credentialRef
      ? `${text.settled.credential} · ${row.credentialRef}`
      : "",
    answeredLine(row, t, language),
  ].filter(Boolean);
}

function RequestDetail({
  row,
  why,
  current,
}: {
  row: Request;
  why: string;
  current?: string;
}) {
  const q = row.question;
  const parts: [string, string | null | undefined][] = [
    [text.detail.why, why],
    [text.detail.current, current],
    [text.detail.question, q.question],
    [text.detail.reason, q.reason],
    [text.detail.blocker, q.blocker],
    [text.detail.activity, q.activity],
    [text.detail.fallback, q.fallback],
    [text.detail.deadline, fullDate(row.deadline)],
  ];
  return (
    <div className="grid gap-4">
      <dl className="grid gap-3 text-[15px] leading-[22px]">
        {parts.map(([name, value]) =>
          value ? (
            <div key={name} className="grid gap-0.5">
              <dt className="text-meta font-semibold text-text-2">{name}</dt>
              <dd className="break-words whitespace-pre-line text-text">
                {value}
              </dd>
            </div>
          ) : null,
        )}
      </dl>
      {row.task != null && <TaskDetail num={row.task} />}
    </div>
  );
}

function useCards(items: InboxItem[], env: CardEnv): Card[] {
  const t = useT();
  const me = useMe();
  const language = useLanguage();
  const actors = useActors();
  const actions = useTaskActions();
  const client = useQueryClient();
  const openTask = useOpenTask();
  const navigate = useNavigate();
  const selection = useSelection();
  const [picked, setPicked] = useState<Record<string, string[]>>({});
  const keyCard = useKeyReviewCard();

  const rows = items.filter((item) => item.requestId);
  const open = useQuery({
    ...opQuery("request.list", { open: true, limit: 50 }),
    enabled: rows.length > 0,
    refetchInterval: 30_000,
  });
  const focusId = env.focus;
  // Every request the Inbox points at that the first page of open ones does
  // not hold (more than 50 open, or one that arrived a moment ago) is loaded
  // by its id, so none turns into a bare "Gesehen".
  const listed = new Set((open.data?.requests ?? []).map((row) => row.id));
  const missing = [
    ...new Set([
      ...rows.map((item) => item.requestId as string),
      ...(focusId ? [focusId] : []),
    ]),
  ].filter((id) => !listed.has(id));
  // By id, not behind the open list: a direct link with no Inbox row, and a
  // list that failed, still get their request. With a list on its way, wait
  // for it first so one page does not turn into many lookups.
  const singles = useQueries({
    queries: missing.map((id) => ({
      ...opQuery("request.list", { id }),
      enabled: rows.length === 0 || !open.isPending,
    })),
  });
  const byId = new Map<string, Request>(
    [
      ...(open.data?.requests ?? []),
      ...singles.flatMap((query) => query.data?.requests ?? []),
    ].map((row) => [row.id, renderRequestCopy(row, language)]),
  );
  // A request read since the Inbox was (a takeover that expired meanwhile)
  // that no longer asks: its row is drawn as a record at once (`asRecord`),
  // and the Inbox is read again so counts and order follow.
  const outdated = rows.some(
    (item) =>
      item.role === "blocker" &&
      byId.get(item.requestId as string)?.asksYou === false,
  );
  useEffect(() => {
    if (outdated)
      void client.invalidateQueries({ queryKey: opKey("inbox.list") });
  }, [outdated, client]);
  /** Still on its way, as opposed to confirmed missing or failed. */
  const lookup = (id: string) => singles[missing.indexOf(id)];
  const unresolved = (id: string) =>
    !byId.has(id) &&
    ((rows.length > 0 && open.isPending) || lookup(id)?.isPending !== false);
  /** The lookup itself failed: that says nothing about the request. */
  const failed = (id: string) => !byId.has(id) && !!lookup(id)?.isError;
  const retry = (id: string): CardOption => ({
    label: text.retry,
    step: true,
    run: async () => {
      await lookup(id)?.refetch();
    },
  });

  const answer = (
    row: Request,
    input: Partial<Parameters<typeof op<"request.answer">>[1]>,
    undoLabel: string,
  ) =>
    actions.run({
      name: "request.answer",
      input: { id: row.id, ...input },
      undoLabel,
    });
  const dismiss = (item: InboxItem): CardOption => ({
    label: text.seen,
    run: () =>
      actions.run({
        name: "inbox.clear",
        input: { id: item.id, action: "seen" },
        undoLabel: text.undo.seen,
      }),
  });

  const cards: Card[] = [];
  const linked = linkedRow(
    focusId,
    rows,
    focusId ? byId.get(focusId) : undefined,
  );
  for (const item of linked ? [...rows, linked] : rows) {
    if (!item.requestId) continue;
    const row = byId.get(item.requestId);
    const key = rowCardKey(item, focusId, row);
    const waits = item.role === "blocker" && row?.asksYou !== false;
    const add = (card: Card) =>
      cards.push(waits ? card : asRecord(card, dismiss(item)));
    if (item.action === "withdrawn" || row?.question.withdrawal) {
      add({
        key,
        type: "request",
        at: item.createdAt,
        eyebrow: "Zurückgezogen",
        title: row?.question.withdrawal
          ? `Zurückgezogen · ${row.question.question} · @${row.question.withdrawal.by}: ${row.question.withdrawal.reason}`
          : (item.title ?? "Zurückgezogen"),
        options: [dismiss(item)],
        items: [item],
      });
      continue;
    }
    if (!row) {
      // Not loaded yet: the card is there, waiting for its text. Only a
      // request the server confirms is gone becomes a plain "Gesehen".
      add({
        key,
        type: "request",
        at: item.createdAt,
        eyebrow: text.eyebrow.settled,
        title: item.title ?? text.eyebrow.settled,
        project: item.project ?? undefined,
        body: unresolved(item.requestId)
          ? text.loading
          : failed(item.requestId)
            ? text.loadFailed
            : undefined,
        options: unresolved(item.requestId)
          ? []
          : failed(item.requestId)
            ? [retry(item.requestId)]
            : [dismiss(item)],
        items: [item],
      });
      continue;
    }
    if (row.state === "answered") {
      if (row.handoff?.returnedAt) {
        const senderId = row.handoff.returnedBy?.at(-1);
        const sender = senderId ? actors.byId.get(senderId) : undefined;
        add({
          key,
          type: "request",
          at: item.createdAt,
          eyebrow: "Zurückgegeben",
          from: sender && { handle: sender.handle, kind: sender.kind },
          title: `Zurückgegeben · ${row.question.question} · ${row.answer ?? row.question.blocker}`,
          open:
            row.task == null ? undefined : () => openTask(row.task as number),
          options: [dismiss(item)],
          items: [item],
        });
      }
      continue;
    }
    const q = row.question;
    const handoffMine =
      !!row.handoff && !!row.to && (row.reviewerId ?? row.ownerId) === me.id;
    const tookOver = takenOver(row) && row.targetId === me.id;
    const expired = row.state === "fallback";
    const kind = row.approval
      ? "approval"
      : row.action
        ? "action"
        : row.clarify
          ? "clarify"
          : row.handoff && row.to && !tookOver
            ? "handoff"
            : row.prompt
              ? "prompt"
              : "ask";
    const why = tookOver
      ? "Du hast diese Übergabe übernommen."
      : text.why[kind](row.from, q.activity);
    const base = {
      key,
      type: "request",
      // An agent is stopped on this until the person acts: it goes first.
      waiting: waits ? `@${row.from}` : undefined,
      due: row.deadline,
      // The Inbox row's arrival, as the server slices the pile (`cardOrder`).
      at: item.createdAt,
      eyebrow: text.eyebrow[kind === "prompt" ? "prompt" : kind],
      chip: kind === "approval" ? ("gold" as const) : undefined,
      why,
      project: item.project ?? undefined,
      detail: <RequestDetail row={row} why={why} />,
      from: { handle: row.from, kind: "agent" as const },
      meta: [
        row.task == null
          ? ""
          : row.taskTitle
            ? t("inbox.linkedTask", {
                task: taskId(row.task),
                title: row.taskTitle,
              })
            : taskId(row.task),
      ].filter(Boolean),
      open: row.task == null ? undefined : () => openTask(row.task as number),
      items: [item],
    };
    const lines = (...parts: (string | null | undefined | false)[]) =>
      parts.filter(Boolean).join("\n") || undefined;
    const reply = (label: string): CardOption => ({
      label,
      tone: "primary",
      swipe: "right",
      run: () => answer(row, { reply: label }, label),
    });

    const review = kind === "approval" && !expired && keyCard(row, base);
    if (review) {
      add(review);
    } else if (kind === "approval") {
      const payload = row.approval?.payload;
      const facts = payload
        ? [
            { name: text.facts.target, value: payload.target },
            { name: text.facts.kind, value: text.kinds[payload.kind] },
            ...payload.values.map(({ name, value }) => ({
              name,
              value: JSON.stringify(value),
            })),
          ]
        : undefined;
      add({
        ...base,
        title: payload?.target ?? text.eyebrow.approval,
        body: !payload ? text.noPayload : undefined,
        ask: expired ? text.expiredApproval : undefined,
        facts: expired ? undefined : facts,
        options: expired
          ? [dismiss(item)]
          : [
              ...(payload
                ? [
                    {
                      label: text.yes[0] as string,
                      hint: text.yes[1],
                      tone: "primary" as const,
                      swipe: "right" as const,
                      // What is approved may be acted on at once: a bare swipe only arms it.
                      arm: true,
                      run: () =>
                        answer(row, { verdict: "yes" }, text.undo.approved),
                    },
                  ]
                : []),
              {
                label: text.no[0] as string,
                tone: "danger" as const,
                swipe: "left" as const,
                run: () => answer(row, { verdict: "no" }, text.undo.denied),
              },
            ],
        replies:
          payload && !expired
            ? [
                {
                  ...text.change,
                  maxLength: fieldLimits.requestReply,
                  run: (note) =>
                    answer(
                      row,
                      { verdict: "change", reply: note },
                      text.undo.change,
                    ),
                },
              ]
            : undefined,
      });
    } else if (kind === "action") {
      // The instruction is the title, where to do it the line under it; one
      // click releases the agent either way, nobody types "done" in a chat.
      const where = row.action?.where || q.blocker;
      // Past its deadline the agent went on with its fallback: nothing to do.
      if (expired) {
        add({
          ...base,
          title: q.question,
          ask: t("inbox.settledExpired", {
            at: fullDate(row.fallbackAt ?? row.deadline),
            agent: row.from,
            fallback: q.fallback,
          }),
          options: [dismiss(item)],
        });
        continue;
      }
      add({
        ...base,
        title: q.question,
        body: lines(where && t("inbox.takeoverWhere", { where })),
        options: [
          {
            label: t("inbox.takeoverDone"),
            hint: t("inbox.takeoverDoneHint", { agent: row.from }),
            tone: "primary",
            swipe: "right",
            run: () => answer(row, { reply: "Erledigt" }, text.undo.done),
          },
        ],
        replies: [
          {
            label: t("inbox.takeoverCannot"),
            placeholder: t("inbox.takeoverCannotPlaceholder", {
              agent: row.from,
            }),
            maxLength: fieldLimits.requestReply,
            run: (reason: string) =>
              answer(
                row,
                { verdict: "no", reply: reason },
                t("inbox.takeoverCannotDone"),
              ),
          },
        ],
      });
    } else if (kind === "clarify" && row.clarify) {
      const clarify = row.clarify;
      const chosen = picked[row.id] ?? [];
      const step = Math.min(chosen.length, clarify.length - 1);
      const current = clarify[step];
      const last = step === clarify.length - 1;
      add({
        ...base,
        question: true,
        detail: (
          <RequestDetail
            row={row}
            why={text.why.clarify(row.from)}
            current={`${current.question}\n${current.options.join(" · ")}`}
          />
        ),
        title: current.question,
        body: lines(q.question, q.activity),
        ask:
          clarify.length > 1
            ? text.stepOf(step + 1, clarify.length)
            : undefined,
        options: [...current.options]
          .sort(
            (a, b) =>
              Number(b === current.recommended) -
              Number(a === current.recommended),
          )
          .map((choice) => ({
            label: choice,
            hint: choice === current.recommended ? text.recommended : undefined,
            tone: choice === current.recommended ? "primary" : undefined,
            swipe: choice === current.recommended ? "right" : undefined,
            step: !last,
            run: last
              ? () =>
                  answer(
                    row,
                    { selections: [...chosen, choice] },
                    deliveryLine(row.from, row),
                  )
              : async () =>
                  setPicked({ ...picked, [row.id]: [...chosen, choice] }),
          })),
        back:
          step > 0
            ? () => {
                setPicked({ ...picked, [row.id]: chosen.slice(0, -1) });
                return true;
              }
            : undefined,
      });
    } else if (kind === "handoff") {
      const decide = (
        decision: "once" | "always" | "deny",
        undoLabel: string,
      ) =>
        actions
          .run({
            name: "request.decide",
            input: { id: row.id, decision },
            undoLabel: undefined,
          })
          .then(() => toast(undoLabel));
      add({
        ...base,
        title: q.question,
        body: lines(
          q.activity,
          q.blocker,
          ...handoffLines(row),
          expired && text.expiredHandoff(q.fallback),
          !expired && row.decision && text.allowed(row.to),
          !expired && !row.decision && !handoffMine && text.waitingFor(row.to),
        ),
        options:
          expired || row.decision || !handoffMine
            ? [dismiss(item)]
            : [
                {
                  label: text.once[0] as string,
                  tone: "primary",
                  swipe: "right",
                  arm: true,
                  undo: "none",
                  run: () => decide("once", text.undo.approved),
                },
                {
                  label: text.deny[0] as string,
                  tone: "danger",
                  swipe: "left",
                  arm: true,
                  undo: "none",
                  run: () => decide("deny", text.undo.denied),
                },
                ...(row.handoff?.shared &&
                row.handoff.form === "text" &&
                row.handoff.capability &&
                me.autonomyPreset !== "approval"
                  ? [
                      {
                        label: "Bis Mitternacht erlauben",
                        hint: row.handoff.capability,
                        arm: true,
                        undo: "none" as const,
                        run: () => decide("always", text.undo.approved),
                      },
                    ]
                  : []),
              ],
      });
    } else if (tookOver && expired) {
      add({
        ...base,
        title: q.question,
        body: text.expiredHandoff(q.fallback),
        options: [dismiss(item)],
      });
    } else if (q.multiple) {
      add({
        ...base,
        question: true,
        title: q.question,
        body: lines(q.blocker, q.reason),
        ...selection(key, q.options, q.recommended, (values) =>
          answer(row, { selections: values }, deliveryLine(row.from, row)),
        ),
      });
    } else {
      const terminalOnly = !!row.prompt && (!row.prompt.interactive || expired);
      // A credential is asked for by the request itself (its credential form):
      // then the card has one private field and nothing else to type into,
      // and says where the value goes before it is sent.
      const credentialAsked = !row.prompt && row.handoff?.form === "credential";
      const destination = row.handoff?.slot
        ? text.destination.slot(row.handoff.slot)
        : text.destination.private(row.from);
      const secretReply = {
        ...text.secret,
        note: destination,
        secret: true,
        maxLength: fieldLimits.credential,
        undo: "none" as const,
        // Straight to the server: the raw value never lives in a cache.
        run: async (credential: string) => {
          try {
            await op("request.answer", { id: row.id, credential });
            await client.invalidateQueries({ queryKey: ["op"] });
          } catch (error) {
            toast.error(errorText(error));
            throw error;
          }
        },
      };
      add({
        ...base,
        question: !terminalOnly && q.options.length > 0,
        title: q.question,
        eyebrow: row.recoveryRunId
          ? "Verlorener Lauf"
          : tookOver
            ? "Übergabe übernommen"
            : base.eyebrow,
        body: lines(
          !tookOver && q.blocker,
          ...handoffLines(row),
          q.reason,
          credentialAsked && destination,
          ...promptLines(row),
          terminalOnly && text.terminal,
        ),
        ask: terminalOnly
          ? undefined
          : expired
            ? text.fallbackApplied(q.fallback)
            : text.until(fullDate(row.deadline), q.fallback),
        options: terminalOnly
          ? !row.prompt?.interactive && row.state === "pending"
            ? [reply(text.seen)]
            : [dismiss(item)]
          : [...q.options]
              .sort(
                (a, b) =>
                  Number(b === q.recommended) - Number(a === q.recommended),
              )
              .map((option) => ({
                label: requestOptionLabel(row.recoveryRunId, option, language),
                hint: option === q.recommended ? text.recommended : undefined,
                tone: option === q.recommended ? "primary" : undefined,
                swipe: option === q.recommended ? "right" : undefined,
                run: () =>
                  answer(row, { reply: option }, deliveryLine(row.from, row)),
              })),
        replies: terminalOnly
          ? undefined
          : [
              credentialAsked
                ? secretReply
                : {
                    ...(tookOver
                      ? {
                          label: "Liefern",
                          placeholder: "Ergebnis der Übergabe",
                        }
                      : text.reply),
                    maxLength: fieldLimits.requestReply,
                    run: (value: string) =>
                      answer(
                        row,
                        { reply: value },
                        deliveryLine(row.from, row),
                      ),
                  },
              ...(tookOver
                ? [
                    {
                      label: "Zurückgeben",
                      placeholder: "Grund für die Rückgabe",
                      maxLength: fieldLimits.requestReturnReason,
                      undo: "none" as const,
                      run: (reason: string) =>
                        actions.run({
                          name: "request.return",
                          input: { id: row.id, reason },
                        }),
                    },
                  ]
                : []),
            ],
      });
    }
  }

  // A request opened from a link whose card is no longer in the pile (answered,
  // expired, withdrawn), or that does not ask this viewer (`rowCardKey`):
  // shown on top as it is, saying what happened.
  const focusInStack = cards.some((card) => card.key === `request:${focusId}`);
  const settled = focusId && !focusInStack ? byId.get(focusId) : undefined;
  const settledStatus = (row: Request) => {
    const at = fullDate(row.answeredAt ?? row.fallbackAt ?? row.deadline);
    const withdrawal = row.question.withdrawal;
    if (withdrawal)
      return t("inbox.settledWithdrawn", {
        by: withdrawal.by,
        reason: withdrawal.reason,
      });
    if (row.closedAt) return t("inbox.settledClosed");
    if (row.action && row.answeredAt)
      return row.verdict === "no"
        ? t("inbox.settledCannot", { at, reason: row.answer ?? "" })
        : t("inbox.settledDone", { at, agent: row.from });
    if (row.answeredAt) return t("inbox.settledAnswered", { at });
    if (row.state === "fallback")
      return t("inbox.settledExpired", {
        at,
        agent: row.from,
        fallback: row.question.fallback,
      });
    return t("inbox.linkReadOnly");
  };
  if (settled)
    cards.push({
      key: `request:${settled.id}`,
      type: "request",
      at: settled.createdAt,
      eyebrow: text.eyebrow.settled,
      from: { handle: settled.from, kind: "agent" },
      title: settled.question.question,
      ask: settledStatus(settled),
      meta:
        settled.task == null
          ? []
          : [
              settled.taskTitle
                ? t("inbox.linkedTask", {
                    task: taskId(settled.task),
                    title: settled.taskTitle,
                  })
                : taskId(settled.task),
            ],
      body:
        settledLines(
          {
            ...settled,
            closedAt: null,
            question: { ...settled.question, withdrawal: undefined },
          },
          t,
          language,
        ).join("\n") || undefined,
      options: [
        {
          label: text.settled.close,
          step: true,
          run: async () => {
            await navigate({ to: "/inbox", search: {} });
          },
        },
      ],
      items: [],
    });
  // A link to a request outside the Inbox: a card while it loads, or fails.
  // One the server does not return (gone, or for someone else) says only
  // that, the same way for both, and leads back to the pile.
  if (focusId && !focusInStack && !byId.has(focusId))
    cards.push({
      key: `request:${focusId}`,
      type: "request",
      at: new Date(0).toISOString(),
      eyebrow: text.eyebrow.settled,
      title: text.eyebrow.settled,
      body: failed(focusId)
        ? text.loadFailed
        : unresolved(focusId)
          ? text.loading
          : t("inbox.linkMissing"),
      options: failed(focusId)
        ? [retry(focusId)]
        : unresolved(focusId)
          ? []
          : [
              {
                label: text.settled.close,
                step: true,
                run: async () => {
                  await navigate({ to: "/inbox", search: {} });
                },
              },
            ],
      items: [],
    });
  return cards;
}

export const cardType: CardType = { id: "request", groupKey, useCards };
