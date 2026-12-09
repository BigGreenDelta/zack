import { useQuery, useQueryClient } from "@tanstack/react-query";
import { createFileRoute, Link } from "@tanstack/react-router";
import type { OpOutput } from "@zack/core";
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
import { shellQueries, useProjects } from "../../shell/data";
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

type MeetingProposal = OpOutput<"meeting.get">["proposals"][number];
const kindLabel = {
  task: "Aufgabe",
  update: "Notiz zu einer Aufgabe",
  decision: "Entscheidung",
} as const;

function ProposalRow({
  proposal,
  busy,
  onDecide,
}: {
  proposal: MeetingProposal;
  busy?: boolean;
  onDecide?: (accept: boolean) => void;
}) {
  const { proposed } = proposal;
  const details = [
    proposal.kind === "update" && proposed.task ? `Z-${proposed.task}` : null,
    proposed.assignee ? `@${proposed.assignee}` : null,
    proposed.dueOn ? `bis ${proposed.dueOn}` : null,
  ].filter(Boolean);
  return (
    <li className="flex flex-col gap-2 px-2 py-3">
      <div className="flex min-w-0 flex-col gap-1">
        <span className="text-eyebrow font-semibold text-text-3">
          {kindLabel[proposal.kind]}
          {details.length ? ` · ${details.join(" · ")}` : ""}
        </span>
        <span className="text-body break-words text-text">
          {proposed.title}
        </span>
        <q className="text-[14px] leading-5 break-words text-text-2">
          {proposal.evidence.quote}
        </q>
      </div>
      {onDecide && (
        <div className="flex justify-end gap-2">
          <Button
            variant="ghost"
            disabled={busy}
            onClick={() => onDecide(false)}
          >
            Verwerfen
          </Button>
          <Button
            variant="primary"
            disabled={busy}
            onClick={() => onDecide(true)}
          >
            Annehmen
          </Button>
        </div>
      )}
    </li>
  );
}

const filedLabel = {
  person: "von Hand zugeordnet",
  series: "wie die Serie",
  inferred: "von Zack vermutet",
} as const;

/** One meeting as a card: what was decided, what is proposed for whom, follow-ups. */
function MeetingPage() {
  const { id } = Route.useParams();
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
  const mine = meeting.proposals.filter(
    (proposal) => proposal.yours && proposal.state === "open",
  );
  const others = meeting.proposals.filter(
    (proposal) => !proposal.yours && proposal.state === "open",
  );
  const decide = (accept: boolean, proposals?: string[]) =>
    run(
      () =>
        op(accept ? "meeting.accept" : "meeting.discard", {
          id,
          ...(proposals ? { proposals } : {}),
        }),
      accept ? "Angenommen." : "Verworfen.",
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
                  run(() => op("meeting.accept", { id }), "Wird ausgewertet.")
                }
              >
                Auswerten
              </Button>
              <Button
                variant="ghost"
                disabled={busy}
                onClick={() =>
                  run(() => op("meeting.discard", { id }), "Nicht ausgewertet.")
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
            title={`Für dich zu entscheiden (${mine.length})`}
            hint={
              meeting.restricted
                ? "Vertraulich: Was du annimmst, sieht das Team. Den Text passt du in der Inbox-Karte an (Details)."
                : "Von Zack aus dem Gesagten gelesen. Erst wenn du annimmst, entsteht etwas."
            }
          >
            <Tile className="flex flex-col gap-2 px-2 py-2">
              <ul className="flex flex-col divide-y divide-line">
                {mine.map((proposal) => (
                  <ProposalRow
                    key={proposal.id}
                    proposal={proposal}
                    busy={busy}
                    onDecide={(accept) => decide(accept, [proposal.id])}
                  />
                ))}
              </ul>
              {mine.length > 1 && (
                <div className="flex justify-end gap-2 px-2 pb-1">
                  <Button
                    variant="ghost"
                    disabled={busy}
                    onClick={() => decide(false)}
                  >
                    Alle verwerfen
                  </Button>
                  <Button
                    variant="primary"
                    disabled={busy}
                    onClick={() => decide(true)}
                  >
                    Alle annehmen
                  </Button>
                </div>
              )}
            </Tile>
          </Section>
        )}
        {others.length > 0 && (
          <Section
            id="proposed-others"
            title={`Wartet auf andere (${others.length})`}
          >
            <Tile className="px-2 py-1.5">
              <ul className="flex flex-col divide-y divide-line">
                {others.map((proposal) => (
                  <ProposalRow key={proposal.id} proposal={proposal} />
                ))}
              </ul>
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
            hint="Angenommene Notizen zu Aufgaben, die es schon gab."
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

        {meeting.provider === "upload" && meeting.restricted && (
          <Section id="sharing" title="Wer es sieht">
            <Tile className="flex flex-wrap items-center gap-3">
              <p className="min-w-0 flex-1 text-body text-text-2">
                Nur du. Teilen zeigt das Meeting mit Text dem ganzen Team.
              </p>
              <Button
                variant="ghost"
                disabled={busy}
                onClick={() =>
                  run(
                    () => op("meeting.file", { id, team: true }),
                    "Mit dem Team geteilt.",
                  )
                }
              >
                Mit dem Team teilen
              </Button>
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
