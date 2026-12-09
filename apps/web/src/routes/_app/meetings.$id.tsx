import { useQuery, useQueryClient } from "@tanstack/react-query";
import { createFileRoute, Link } from "@tanstack/react-router";
import { useState } from "react";
import { errorText, op, opKey, opQuery } from "../../lib/api";
import {
  decision,
  forget,
  type MeetingProposal,
  ProposalReview,
} from "../../meetings/ProposalReview";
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
  const open = meeting.proposals.filter(
    (proposal) => proposal.state === "open",
  );
  const mine = open.filter((proposal) => proposal.yours);
  const others = open.filter((proposal) => !proposal.yours);
  // Exactly the proposals shown, with the wording as shown; no undo.
  const decide = (accept: boolean, shown: MeetingProposal[]) =>
    run(
      async () => {
        await (accept
          ? op("meeting.accept", decision(id, shown))
          : op("meeting.discard", {
              id,
              proposals: shown.map((row) => row.id),
            }));
        forget(shown);
      },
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
        {meeting.state === "asking" && meeting.yours && (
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
                    () => op("meeting.accept", { id, read: true }),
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
                    () => op("meeting.discard", { id, skip: true }),
                    "Nicht ausgewertet, Text gelöscht.",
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
            title={`Für dich zu entscheiden (${mine.length})`}
            hint="Von Zack aus dem Gesagten gelesen. Was du annimmst, sieht das Team so, wie es hier steht; passe den Text vorher an."
          >
            <Tile className="px-3 py-1">
              <ProposalReview
                proposals={mine}
                busy={busy}
                onDecide={(accept, shown) => void decide(accept, shown)}
              />
            </Tile>
          </Section>
        )}
        {others.length > 0 && (
          <Section
            id="proposed-others"
            title={`Offen (${others.length})`}
            hint="Darüber entscheidet, wem das Meeting gehört."
          >
            <Tile className="px-3 py-1">
              <ProposalReview proposals={others} />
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

        <Share
          meeting={meeting}
          busy={busy}
          onShare={() =>
            run(
              () => op("meeting.file", { id, team: true }),
              "Mit dem Team geteilt.",
            )
          }
        />

        <Section id="filing" title="Projekt">
          <Tile className="flex flex-wrap items-center gap-3">
            <label className="flex min-w-0 flex-1 items-center gap-3">
              <span className="sr-only">Projekt des Meetings</span>
              <select
                className="well select-field h-10 min-w-0 flex-1 rounded-control px-3 text-body text-text outline-none"
                value={meeting.project?.slug ?? ""}
                disabled={busy || !meeting.yours}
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

/**
 * Who sees the meeting. Only its owner until shared; sharing is one step,
 * said before it is taken, and cannot be taken back: what people read once
 * cannot be unread, so there is no button that pretends otherwise.
 */
function Share({
  meeting,
  busy,
  onShare,
}: {
  meeting: { yours: boolean; shared: boolean };
  busy: boolean;
  onShare: () => void;
}) {
  const [asking, setAsking] = useState(false);
  if (meeting.shared)
    return (
      <Section id="sharing" title="Wer es sieht">
        <Tile>
          <p className="text-body text-text-2">
            Das ganze Team: das Meeting, sein Text und die Vorschläge.
          </p>
        </Tile>
      </Section>
    );
  if (!meeting.yours) return null;
  return (
    <Section id="sharing" title="Wer es sieht">
      <Tile className="flex flex-col gap-3">
        <p className="text-body text-text-2">
          {asking
            ? "Ab jetzt sieht das ganze Team dieses Meeting, seinen Text und die Vorschläge, auch was später dazukommt. Das lässt sich nicht zurücknehmen. Entscheiden kannst weiter nur du."
            : "Nur du. Was du annimmst, sieht das Team; das Meeting selbst bleibt bei dir."}
        </p>
        <div className="flex flex-wrap justify-end gap-2">
          {asking ? (
            <>
              <Button
                variant="ghost"
                disabled={busy}
                onClick={() => setAsking(false)}
              >
                Abbrechen
              </Button>
              <Button
                variant="primary"
                disabled={busy}
                onClick={() => {
                  setAsking(false);
                  onShare();
                }}
              >
                Endgültig teilen
              </Button>
            </>
          ) : (
            <Button
              variant="ghost"
              disabled={busy}
              onClick={() => setAsking(true)}
            >
              Mit dem Team teilen
            </Button>
          )}
        </div>
      </Tile>
    </Section>
  );
}
