import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type PlainKey, useT } from "../i18n";
import { useMe } from "../shell/data";
import { activity, type Dashboard, liveChores, personal } from "./chores";

export function PersonalChores() {
  const { data } = useQuery(liveChores);
  const me = useMe();
  const work = data?.work.filter((row) => personal(row.job));
  const works = data?.agents.some((a) => a.enabled && a.personId === me.id);
  if (!work || (!work.length && !works)) return null;
  return <ChoreActivity work={work} own />;
}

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
        {t(own ? "webAgents.chorePersonal" : "webAgents.choreOpen")}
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
          ? row.held
            ? "saved.held"
            : personal(row.job)
              ? "webAgents.choreWaitingOwn"
              : picked
                ? "webAgents.choreWaiting"
                : "webAgents.choreNoPicks"
          : row.state === "answered" && row.reason
            ? choreReason[row.reason]
            : "webAgents.choreWorking";
        const by = waiting
          ? null
          : row.agent
            ? `@${row.agent}`
            : row.state === "provider"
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
            </span>
          </div>
        );
      })}
      {/* The word is in every such entry, also before History can filter by type. */}
      <Link
        to="/verlauf"
        search={{ suche: "chore" }}
        className="touch-hit self-start text-meta text-text-2 underline decoration-line-strong underline-offset-4 hover-fine:text-text"
      >
        {t("webAgents.choreEnded")}
      </Link>
    </section>
  );
}

export const choreReason = {
  format: "webAgents.choreFormat",
  program: "webAgents.choreProgram",
  timeout: "webAgents.choreTimeout",
  access: "webAgents.choreAccessLost",
  changed: "webAgents.choreChanged",
  cap: "webAgents.choreCap",
} as const;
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
