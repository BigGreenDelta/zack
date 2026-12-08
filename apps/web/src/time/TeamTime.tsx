import { useQueries, useQuery } from "@tanstack/react-query";
import { useId, useState } from "react";
import { errorText, opQuery } from "../lib/api";
import { useActors } from "../shell/data";
import { useOpenTask } from "../shell/shell-state";
import { weightLabel } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Textarea } from "../ui/Input";
import { IconClock, IconComment } from "../ui/icons";
import { toast } from "../ui/Toast";
import { useTimeSettings, useTimeWrite } from "./actions";
import { EntryLine } from "./Day";
import {
  clockTime,
  dayLabel,
  duration,
  type Finding,
  findingText,
  freezeReason,
  localDate,
  plusDays,
  weekNumber,
} from "./model";
import { RangePicker, useRange } from "./Report";
import { CapacityBar, Quiet, TimeSection } from "./ui";
import { WeekGrid } from "./Week";

type Review = { actor: string; week: string };
const rank = { error: 0, warning: 1, info: 2 } as const;

export function TeamTime({
  today,
  openReview,
}: {
  today: string;
  openReview?: Review;
}) {
  const range = useRange(today);
  const actors = useActors();
  const openTask = useOpenTask();
  const { zone } = useTimeSettings();
  const [picked, setPicked] = useState<Review | null | undefined>();
  const [detail, setDetail] = useState<Finding>();
  const review = picked === undefined ? openReview : picked;
  const overview = useQuery({
    ...opQuery("time.overview", range.range),
    enabled: range.valid,
  });
  const audit = useQuery({
    ...opQuery("time.audit", range.range),
    enabled: range.valid,
  });
  const report = useQuery({
    ...opQuery("time.report", {
      ...range.range,
      groupBy: ["task"],
      finishedOnly: true,
    }),
    enabled: range.valid,
  });
  const top = [...(report.data?.rows ?? [])]
    .filter((row) => row.key)
    .sort((a, b) => b.seconds - a.seconds)
    .slice(0, 7);
  const tasks = useQueries({
    queries: top.map((row) => opQuery("task.get", { id: row.key ?? "" })),
  });
  const findings = [...(audit.data?.findings ?? [])].sort(
    (a, b) => rank[a.severity] - rank[b.severity],
  );
  const grouped = new Map<string, Finding[]>();
  for (const finding of findings) {
    const key = finding.people[0] ?? "";
    const list = grouped.get(key) ?? [];
    list.push(finding);
    grouped.set(key, list);
  }
  return (
    <div className="space-y-4">
      <RangePicker model={range} />
      {!range.valid && (
        <FieldMessage>Wähle ein Enddatum nach dem Startdatum.</FieldMessage>
      )}
      {overview.isError && (
        <FieldMessage>{errorText(overview.error)}</FieldMessage>
      )}
      <div className="grid grid-cols-1 items-start gap-4 xl:grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)]">
        <TimeSection title="Teamzeit">
          <div className="divide-y divide-line">
            {overview.data?.people.map((person) => {
              const profile = actors.byHandle.get(person.handle);
              const timer = person.currentTimer;
              return (
                <div
                  key={person.id}
                  className="space-y-2 py-3 first:pt-0 last:pb-0"
                >
                  <div className="flex items-start gap-2.5">
                    <Avatar actor={profile ?? { ...person, kind: "human" }} />
                    <div className="min-w-0 flex-1">
                      <p className="truncate font-semibold">{person.name}</p>
                      {profile && !profile.signedIn && (
                        <p className="text-[12px] text-text-3">
                          Noch nicht angemeldet
                        </p>
                      )}
                    </div>
                    <span className="shrink-0 font-mono text-meta text-text-2">
                      {duration(person.seconds)} /{" "}
                      {duration(person.capacitySeconds)}
                    </span>
                  </div>
                  <CapacityBar
                    seconds={person.seconds}
                    capacity={person.capacitySeconds}
                  />
                  {timer && (
                    <button
                      type="button"
                      className="flex max-w-full items-center gap-1.5 truncate py-1 text-left text-meta text-strom"
                      onClick={() => {
                        if (timer.task) openTask(timer.task.num);
                      }}
                      disabled={!timer.task}
                    >
                      <IconClock size={14} />
                      <span className="truncate">
                        {timer.task?.title ??
                          timer.project?.name ??
                          "Timer läuft"}
                      </span>
                      <span className="shrink-0 text-text-3">
                        seit {clockTime(timer.startedAt, zone)}
                      </span>
                    </button>
                  )}
                  <p className="flex flex-wrap gap-x-3 text-[12px] text-text-3">
                    <span>
                      {Math.round(person.billableShare * 100)} % abrechenbar
                    </span>
                    <span
                      title={person.daysWithoutTime
                        .flatMap((day) => (day ? dayLabel(day) : []))
                        .join(", ")}
                    >
                      {person.daysWithoutTime.length}{" "}
                      {person.daysWithoutTime.length === 1 ? "Tag" : "Tage"}{" "}
                      ohne Zeit
                    </span>
                    {person.lastActivity && (
                      <span>
                        Zuletzt {dayLabel(localDate(person.lastActivity, zone))}
                      </span>
                    )}
                  </p>
                </div>
              );
            })}
            {!overview.data && !overview.isError && range.valid && (
              <Quiet>Teamzeit wird geladen …</Quiet>
            )}
          </div>
        </TimeSection>
        <div className="space-y-4">
          <TimeSection title="Zur Freigabe">
            {overview.data?.pendingWeeks.length === 0 && (
              <Quiet>Keine Woche wartet auf Freigabe.</Quiet>
            )}
            <div className="divide-y divide-line">
              {overview.data?.pendingWeeks.map((item) => (
                <div
                  key={item.id}
                  className="flex flex-wrap items-center justify-between gap-2 py-2.5"
                >
                  <span className="text-meta">
                    <span className="font-semibold">
                      {item.person
                        ? (actors.byHandle.get(item.person)?.name ??
                          item.person)
                        : "Unbekannt"}
                    </span>{" "}
                    · KW {weekNumber(item.week)}
                  </span>
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={!item.person}
                    onClick={() => {
                      if (item.person)
                        setPicked({ actor: item.person, week: item.week });
                    }}
                  >
                    Woche prüfen
                  </Button>
                </div>
              ))}
            </div>
          </TimeSection>
          <TimeSection title="Zeit auf Aufgaben">
            {!top.length && <Quiet>Keine Zeit auf Aufgaben im Zeitraum.</Quiet>}
            <div className="divide-y divide-line">
              {top.map((row, i) => (
                <div
                  className="grid grid-cols-[minmax(0,1fr)_auto] gap-2 py-2 text-meta"
                  key={row.key}
                >
                  <button
                    type="button"
                    className="min-w-0 truncate text-left hover-fine:text-strom"
                    onClick={() => openTask(Number(row.key?.slice(2)))}
                  >
                    {row.label}
                  </button>
                  <span className="font-mono">{duration(row.seconds)}</span>
                  <span className="text-[12px] text-text-3">
                    {row.key}
                    {tasks[i].data
                      ? ` · ${weightLabel[tasks[i].data.weight]}`
                      : ""}
                  </span>
                </div>
              ))}
            </div>
          </TimeSection>
        </div>
      </div>
      <TimeSection
        title="Auffälligkeiten"
        action={
          <span className="font-mono text-meta text-text-2">
            {audit.data?.findings.length ?? "–"}
          </span>
        }
      >
        {audit.isError && <FieldMessage>{errorText(audit.error)}</FieldMessage>}
        {!findings.length && audit.data && (
          <Quiet>Keine Auffälligkeiten im Zeitraum.</Quiet>
        )}
        <div className="grid gap-3 lg:grid-cols-2">
          {[...grouped].map(([handle, items]) => (
            <details
              key={handle}
              className="rounded-card border border-line p-3"
              open
            >
              <summary className="cursor-pointer text-meta font-semibold">
                {actors.byHandle.get(handle)?.name ?? handle}{" "}
                <span className="ml-1 font-mono text-text-3">
                  {items.length}
                </span>
              </summary>
              <ul className="mt-1 divide-y divide-line">
                {items.map((item) => (
                  <li
                    key={JSON.stringify([
                      item.kind,
                      item.date,
                      item.entries,
                      item.tasks,
                    ])}
                  >
                    <button
                      type="button"
                      className="flex min-h-10 w-full items-center gap-2 py-1.5 text-left text-meta hover-fine:text-text"
                      onClick={() => setDetail(item)}
                    >
                      <span
                        className={`size-1.5 shrink-0 rounded-full ${item.severity === "error" ? "bg-glut" : item.severity === "warning" ? "bg-bernstein" : "bg-strom"}`}
                      />
                      {findingText(item)}
                    </button>
                  </li>
                ))}
              </ul>
            </details>
          ))}
        </div>
      </TimeSection>
      <Dialog
        open={Boolean(detail)}
        onOpenChange={(open) => {
          if (!open) setDetail(undefined);
        }}
        title="Auffälligkeit prüfen"
        className="max-h-[80vh] overflow-y-auto"
      >
        {detail && <FindingDetail finding={detail} />}
      </Dialog>
      <Dialog
        open={Boolean(review)}
        onOpenChange={(open) => {
          if (!open) setPicked(null);
        }}
        title={
          review
            ? `Woche prüfen · ${actors.byHandle.get(review.actor)?.name ?? review.actor}`
            : "Woche prüfen"
        }
        className="max-h-[86vh] overflow-y-auto sm:!w-[min(940px,calc(100vw-32px))]"
      >
        {review && (
          <WeekReview
            key={`${review.actor}:${review.week}`}
            review={review}
            today={today}
            close={() => setPicked(null)}
          />
        )}
      </Dialog>
    </div>
  );
}

function WeekReview({
  review,
  today,
  close,
}: {
  review: Review;
  today: string;
  close: () => void;
}) {
  const audit = useQuery(
    opQuery("time.audit", {
      actor: review.actor,
      from: review.week,
      to: plusDays(review.week, 6),
    }),
  ).data;
  const sheet = useQuery(opQuery("time.week", review)).data;
  const { write, busy } = useTimeWrite();
  const [returning, setReturning] = useState(false);
  const [note, setNote] = useState("");
  const id = useId();
  const decide = (approved: boolean) => {
    void (
      approved
        ? write("time.approve", review, "Woche freigegeben")
        : write("time.reject", { ...review, note }, "Woche zurückgegeben")
    )
      .then(close)
      .catch((error) => toast.error(errorText(error)));
  };
  return (
    <div className="space-y-4 p-5">
      <WeekGrid week={review.week} actor={review.actor} today={today} review />
      <TimeSection title="Auffälligkeiten">
        {audit?.findings.length ? (
          <ul className="space-y-1 text-meta text-text-2">
            {audit.findings.map((item) => (
              <li
                key={JSON.stringify([
                  item.kind,
                  item.date,
                  item.entries,
                  item.tasks,
                ])}
              >
                {findingText(item)}
              </li>
            ))}
          </ul>
        ) : (
          <Quiet>Keine Auffälligkeiten.</Quiet>
        )}
      </TimeSection>
      {sheet?.state === "submitted" && (
        <div>
          {returning && (
            <label htmlFor={id} className="time-field mb-3">
              Was soll geprüft werden?
              <Textarea
                id={id}
                value={note}
                onChange={(event) => setNote(event.target.value)}
              />
            </label>
          )}
          <div className="flex flex-wrap justify-end gap-2">
            <Button
              variant="secondary"
              disabled={busy || (returning && !note.trim())}
              onClick={() => {
                if (returning) decide(false);
                else setReturning(true);
              }}
            >
              Zurückgeben
            </Button>
            <Button
              variant="primary"
              disabled={busy}
              onClick={() => decide(true)}
            >
              Woche freigeben
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

function FindingDetail({ finding }: { finding: Finding }) {
  const { config, zone } = useTimeSettings();
  const person = finding.people[0];
  const query = useQuery({
    ...opQuery("time.list", {
      actor: "*",
      ids: finding.entries.slice(0, 500),
      limit: 500,
    }),
    enabled: Boolean(finding.entries.length),
  });
  const rows =
    query.data?.entries.filter((entry) => finding.entries.includes(entry.id)) ??
    [];
  const [comment, setComment] = useState("");
  const id = useId();
  const { write, busy } = useTimeWrite();
  return (
    <div className="space-y-3 p-5">
      <p className="text-body text-bernstein">{findingText(finding)}</p>
      <div className="divide-y divide-line">
        {rows.map((entry) => (
          <EntryLine
            key={entry.id}
            entry={entry}
            lock={freezeReason(entry, config, zone)}
          />
        ))}
      </div>
      {finding.entries.length > 0 && rows.length === 0 && query.isSuccess && (
        <Quiet>Die Einträge sind nicht mehr verfügbar.</Quiet>
      )}
      {finding.tasks[0] && (
        <form
          className="space-y-2"
          onSubmit={(event) => {
            event.preventDefault();
            if (!comment.trim()) return;
            void write(
              "comment.add",
              { id: finding.tasks[0], text: comment },
              "Kommentar hinzugefügt",
            )
              .then(() => setComment(""))
              .catch((error) => toast.error(errorText(error)));
          }}
        >
          <label htmlFor={id} className="time-field">
            Kommentar zu Z-{finding.tasks[0]}
            <Textarea
              id={id}
              value={comment}
              onChange={(event) => setComment(event.target.value)}
            />
          </label>
          <Button
            type="submit"
            variant="secondary"
            icon={<IconComment size={15} />}
            disabled={!comment.trim() || busy}
          >
            Kommentieren
          </Button>
        </form>
      )}
      {person && (
        <Button
          variant="primary"
          disabled={busy}
          onClick={() => {
            void write(
              "task.create",
              {
                title: "Zeiteintrag prüfen",
                body: `${findingText(finding)}${finding.tasks[0] ? ` · Z-${finding.tasks[0]}` : ""}`,
                assignee: person,
                project: rows[0]?.project?.slug,
              },
              "Rückfrage erstellt",
            ).catch((error) => toast.error(errorText(error)));
          }}
        >
          Bei @{person} nachfragen
        </Button>
      )}
    </div>
  );
}
