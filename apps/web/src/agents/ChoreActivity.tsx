import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type PlainKey, useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import { activity, type Dashboard, liveChores, personal } from "./chores";

export function PersonalChores() {
  const { data } = useQuery(liveChores);
  const work = data?.work.filter((row) => personal(row.job));
  if (!work?.length) return null;
  return <ChoreActivity work={work} own />;
}

function Retry({ id }: { id: string }) {
  const t = useT();
  const client = useQueryClient();
  const again = useMutation({
    mutationFn: () => op("ai.chore_retry", { id }),
    onSuccess: () =>
      client.invalidateQueries({ queryKey: liveChores.queryKey }),
  });
  if (again.data?.queued === false)
    return <span className="text-text-2">{t("webAgents.choreChanged")}</span>;
  return (
    <>
      <Button
        variant="secondary"
        size="sm"
        disabled={again.isPending}
        onClick={() => again.mutate()}
      >
        {t("webInbox.tryAgain")}
      </Button>
      {again.isError && <FieldMessage>{errorText(again.error)}</FieldMessage>}
    </>
  );
}

const outcomes = {
  format: "webAgents.choreFormat",
  program: "webAgents.choreProgram",
  timeout: "webAgents.choreTimeout",
  access: "webAgents.choreAccessLost",
  changed: "webAgents.choreChanged",
  cap: "webAgents.choreCap",
} as const;

export function ChoreActivity({
  work,
  own = false,
  picked = true,
}: {
  work: Dashboard["work"];
  own?: boolean;
  picked?: boolean;
}) {
  const t = useT();
  return (
    <section className="glass-tile flex flex-col gap-2 rounded-[18px] px-4 py-3">
      <h3 className="text-body font-semibold text-text">
        {t(own ? "webAgents.chorePersonal" : "webAgents.choreWeek")}
      </h3>
      {own && (
        <p className="text-meta text-text-2">{t("webAgents.choreSelf")}</p>
      )}
      {!work.length && (
        <p className="text-meta text-text-2">{t("webAgents.choreEmpty")}</p>
      )}
      {activity(work).map((row) => {
        const waiting = row.state === "waiting";
        const state = waiting
          ? personal(row.job)
            ? "webAgents.choreWaitingOwn"
            : picked
              ? "webAgents.choreWaiting"
              : "webAgents.choreNoPicks"
          : row.state === "obsolete"
            ? outcomes.changed
            : row.state === "failed"
              ? row.reason
                ? outcomes[row.reason]
                : "webAgents.choreFailed"
              : row.state === "answered" && row.reason
                ? outcomes[row.reason]
                : row.state === "done"
                  ? row.retried
                    ? "webAgents.choreRetried"
                    : "webAgents.choreDone"
                  : "webAgents.choreWorking";
        const by = waiting
          ? null
          : row.agent
            ? `@${row.agent}`
            : row.state === "provider" || row.state === "done"
              ? t("webAgents.choreProvider")
              : null;
        return (
          <div
            key={row.key}
            className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 text-meta [overflow-wrap:anywhere]"
          >
            <span className="text-text">
              {row.count > 1 && <span className="tabular">{row.count} × </span>}
              {jobLabelKey[row.job] ? t(jobLabelKey[row.job]) : row.job}
              {row.source && (
                <>
                  :{" "}
                  <Link
                    to="/wiki/saved/$id"
                    params={{ id: row.source.id }}
                    className="underline decoration-line-strong underline-offset-[3px] outline-none hover-fine:decoration-current focus-visible:outline-solid"
                  >
                    {row.source.title}
                  </Link>
                </>
              )}
              {row.urgent && (
                <span className="text-bernstein">
                  {" "}
                  · {t("webAgents.choreUrgent")}
                </span>
              )}
            </span>
            <span className={waiting ? "text-bernstein" : "text-text-2"}>
              {by && <>{by} · </>}
              {t(state)}
              {row.state === "failed" &&
                row.reason !== "changed" &&
                row.attempts > 0 && (
                  <>
                    {" "}
                    ·{" "}
                    {row.attempts === 1
                      ? t("webAgents.choreOneTry")
                      : t("webAgents.choreTries", { count: row.attempts })}
                  </>
                )}
            </span>
            {row.retryId && <Retry id={row.retryId} />}
          </div>
        );
      })}
    </section>
  );
}
export const jobLabelKey: Record<string, PlainKey> = {
  "source.extract": "serverAi.jobSourceExtract",
  "source.voice": "serverAi.jobSourceVoice",
  "source.file": "serverAi.jobSourceFile",
  "agent.chat": "serverAi.jobAgentChat",
  "agent.authorize": "serverAi.jobAgentAuthorize",
  "memory.stand": "serverAi.jobMemoryStand",
  "memory.merge": "serverAi.jobMemoryMerge",
  "memory.check": "serverAi.jobMemoryCheck",
  "memory.playbook": "serverAi.jobMemoryPlaybook",
  "memory.intake": "serverAi.jobMemoryIntake",
  "meeting.summary": "serverAi.jobMeetingSummary",
  "meeting.extract": "serverAi.jobMeetingExtract",
  "meeting.match": "serverAi.jobMeetingMatch",
  "meeting.briefing": "serverAi.jobMeetingBriefing",
};
