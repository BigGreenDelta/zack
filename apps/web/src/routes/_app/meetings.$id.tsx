import { useQuery, useQueryClient } from "@tanstack/react-query";
import { createFileRoute, Link } from "@tanstack/react-router";
import { useState } from "react";
import { errorText, op, opKey, opQuery } from "../../lib/api";
import {
  Points,
  providerName,
  Section,
  TaskRow,
  Tile,
  when,
} from "../../meetings/parts";
import { shellQueries, useMe, useProjects } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { Button } from "../../ui/Button";
import { Chip } from "../../ui/Chip";
import { EmptyState } from "../../ui/EmptyState";
import { toast } from "../../ui/Toast";

const meetingQuery = (id: string) => opQuery("meeting.get", { id });

export const Route = createFileRoute("/_app/meetings/$id")({
  loader: ({ context, params }) =>
    context.queryClient.query(meetingQuery(params.id)).catch(() => null),
  head: () => ({ meta: [{ title: "Meeting · Zack" }] }),
  component: MeetingPage,
});

const filedLabel = {
  person: "von Hand zugeordnet",
  series: "wie die Serie",
  inferred: "von Zack vermutet",
} as const;

/** One meeting as a card: what was decided, what is proposed for whom, follow-ups. */
function MeetingPage() {
  const { id } = Route.useParams();
  const me = useMe();
  const client = useQueryClient();
  const projects = useProjects();
  const { data: meeting, error } = useQuery(meetingQuery(id));
  const [busy, setBusy] = useState(false);
  if (error || meeting === null)
    return (
      <PageColumn>
        <PageHeader title="Meeting" />
        <EmptyState>Dieses Meeting gibt es nicht (mehr).</EmptyState>
      </PageColumn>
    );
  if (!meeting) return null;

  const refresh = () =>
    Promise.all([
      client.invalidateQueries({ queryKey: opKey("meeting.get") }),
      client.invalidateQueries({ queryKey: shellQueries.inbox.queryKey }),
    ]);
  const run = async (work: () => Promise<unknown>, done: string) => {
    setBusy(true);
    try {
      await work();
      await refresh();
      toast(done);
    } catch (failure) {
      toast(errorText(failure));
    } finally {
      setBusy(false);
    }
  };
  const mine = meeting.tasks.filter(
    (task) =>
      task.status === "draft" &&
      (task.assignee === me.handle || !task.assignee),
  );
  const people = meeting.people.map(
    (person) => person.name + (person.external ? " (extern)" : ""),
  );

  return (
    <PageColumn>
      <PageHeader
        title={meeting.title}
        meta={`${providerName[meeting.provider]} · ${when(meeting.startedAt)} · ${people.join(", ")}`}
      />
      <div className="flex flex-col gap-8">
        {meeting.state === "asking" && (
          <Tile className="flex flex-col gap-3">
            <p className="text-body text-text">
              {meeting.external
                ? "Externe waren dabei. Soll Zack dieses Meeting auswerten?"
                : "Soll Zack dieses Meeting auswerten?"}
            </p>
            <div className="flex flex-wrap gap-2">
              <Button
                variant="primary"
                disabled={busy}
                onClick={() =>
                  run(
                    () => op("meeting.decide", { id, process: true }),
                    "Wird ausgewertet.",
                  )
                }
              >
                Auswerten
              </Button>
              <Button
                variant="ghost"
                disabled={busy}
                onClick={() =>
                  run(
                    () => op("meeting.decide", { id, process: false }),
                    "Nicht ausgewertet.",
                  )
                }
              >
                Nicht auswerten
              </Button>
            </div>
          </Tile>
        )}
        {(meeting.state === "waiting" || meeting.state === "processing") && (
          <Tile>
            <p className="text-body text-text-2">
              {meeting.state === "waiting"
                ? "Zack wartet noch auf Transkript oder Notizen."
                : "Zack liest das Meeting gerade."}
            </p>
          </Tile>
        )}
        {meeting.state === "agent" && (
          <Tile>
            <p className="text-body text-text-2">
              {String(
                meeting.agent?.reason ?? "Die KI ist gerade nicht verfügbar.",
              )}{" "}
              Ein verbundener Agent wertet das Meeting aus
              {meeting.agent?.task ? ` (Z-${meeting.agent.task})` : ""}.
            </p>
          </Tile>
        )}

        {mine.length > 0 && (
          <Section
            id="proposed"
            title={`Für dich vorgeschlagen (${mine.length})`}
            hint="Antippen öffnet die Aufgabe; dort änderst du Titel, Person oder Datum."
          >
            <Tile className="flex flex-col gap-2 px-2 py-2">
              <ul className="flex flex-col">
                {mine.map((task) => (
                  <TaskRow key={task.num} task={task} />
                ))}
              </ul>
              <div className="flex justify-end px-2 pb-1">
                <Button
                  variant="primary"
                  disabled={busy}
                  onClick={() =>
                    run(
                      () => op("meeting.accept", { id }),
                      mine.length === 1
                        ? "Aufgabe übernommen."
                        : `${mine.length} Aufgaben übernommen.`,
                    )
                  }
                >
                  Alle annehmen
                </Button>
              </div>
            </Tile>
          </Section>
        )}

        <Section id="summary" title="Besprochen">
          <Tile className="flex flex-col gap-4">
            <div className="flex flex-col gap-1.5">
              <h3 className="text-eyebrow font-semibold text-text-3">
                Entschieden
              </h3>
              <Points
                items={meeting.summary.decisions}
                empty="Nichts festgehalten."
              />
            </div>
            {meeting.summary.open.length > 0 && (
              <div className="flex flex-col gap-1.5">
                <h3 className="text-eyebrow font-semibold text-text-3">
                  Offen
                </h3>
                <Points items={meeting.summary.open} />
              </div>
            )}
          </Tile>
        </Section>

        {meeting.tasks.length > 0 && (
          <Section id="tasks" title="Alle Aufgaben aus dem Meeting">
            <Tile className="px-2 py-1.5">
              <ul className="flex flex-col">
                {meeting.tasks.map((task) => (
                  <TaskRow key={task.num} task={task} />
                ))}
              </ul>
            </Tile>
          </Section>
        )}
        {meeting.mentioned.length > 0 && (
          <Section
            id="mentioned"
            title="Schon vorhanden"
            hint="Hier hat Zack kommentiert statt doppelt anzulegen."
          >
            <Tile className="px-2 py-1.5">
              <ul className="flex flex-col">
                {meeting.mentioned.map((task) => (
                  <TaskRow key={task.num} task={{ ...task, assignee: null }} />
                ))}
              </ul>
            </Tile>
          </Section>
        )}

        {meeting.followUps && meeting.followUps.tasks.length > 0 && (
          <Section
            id="follow-ups"
            title="Vom letzten Mal"
            hint={
              <Link
                to="/meetings/$id"
                params={{ id: meeting.followUps.meeting.id }}
                className="underline decoration-text-3 underline-offset-2"
              >
                {meeting.followUps.meeting.title},{" "}
                {when(meeting.followUps.meeting.startedAt)}
              </Link>
            }
          >
            <Tile className="px-2 py-1.5">
              <ul className="flex flex-col">
                {meeting.followUps.tasks.map((task) => (
                  <TaskRow key={task.num} task={task} />
                ))}
              </ul>
            </Tile>
          </Section>
        )}

        <Section id="filing" title="Projekt">
          <Tile className="flex flex-wrap items-center gap-3">
            <label className="flex min-w-0 flex-1 items-center gap-3">
              <span className="sr-only">Projekt des Meetings</span>
              <select
                className="well select-field h-10 min-w-0 flex-1 rounded-control px-3 text-body text-text outline-none"
                value={meeting.project?.slug ?? ""}
                disabled={busy}
                onChange={(event) =>
                  run(
                    () =>
                      op("meeting.file", { id, project: event.target.value }),
                    "Gemerkt, auch für die nächsten Meetings der Serie.",
                  )
                }
              >
                {!meeting.project && <option value="">Kein Projekt</option>}
                {projects.list
                  .filter((project) => !project.archivedAt)
                  .map((project) => (
                    <option key={project.slug} value={project.slug}>
                      {project.name}
                    </option>
                  ))}
              </select>
            </label>
            {meeting.filed && <Chip>{filedLabel[meeting.filed]}</Chip>}
          </Tile>
        </Section>
      </div>
    </PageColumn>
  );
}
