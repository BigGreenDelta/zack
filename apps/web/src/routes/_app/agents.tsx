import { createFileRoute } from "@tanstack/react-router";
import { t as translate } from "@zack/i18n";
import type { ReactNode } from "react";
import { AgentList } from "../../agents/AgentList";
import { AgentSettings } from "../../agents/AgentSettings";
import { Autonomy } from "../../agents/Autonomy";
import { RecentAgentWork } from "../../agents/Connect";
import { Connections } from "../../agents/Connections";
import { PromptHero } from "../../agents/PromptHero";
import { allAgentsQuery, promptQuery, tokensQuery } from "../../agents/queries";
import { TeamTabs } from "../../classic/TeamTabs";
import { useT } from "../../i18n";
import { HandoffLog } from "../../inbox/RequestCards";
import { useClassic } from "../../settings/view";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { Fold } from "../../ui/Fold";

export const Route = createFileRoute("/_app/agents")({
  validateSearch: (search: Record<string, unknown>): { neu?: true } =>
    search.neu === true ? { neu: true } : {},
  loader: ({ context }) =>
    Promise.all([
      context.queryClient.query(tokensQuery()),
      context.queryClient.query(allAgentsQuery),
      context.queryClient
        .query(promptQuery(context.language))
        .catch(() => null),
    ]),
  head: ({ match }) => ({
    meta: [{ title: translate(match.context.language, "webAgents.pageTitle") }],
  }),
  component: Agents,
});

function Section({
  id,
  title,
  hint,
  children,
}: {
  id: string;
  title: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <section aria-labelledby={id} className="flex flex-col gap-3">
      <div>
        <h2 id={id} className="text-title font-semibold text-text">
          {title}
        </h2>
        {hint && <p className="mt-0.5 text-meta text-text-2">{hint}</p>}
      </div>
      {children}
    </section>
  );
}

/**
 * `/agents`: connect an agent (the prompt, other ways
 * inside it), your agents with what they did lately, and the settings that
 * are set once.
 */
function Agents() {
  const t = useT();
  const { neu } = Route.useSearch();
  const classic = useClassic();
  return (
    <PageColumn>
      <PageHeader
        title={t("nav.agents")}
        meta={t("webAgents.intro")}
        tabs={classic ? <TeamTabs value="agents" /> : undefined}
      />
      <div className="flex flex-col gap-10">
        <PromptHero />
        <Section
          id="my-agents"
          title={t("webAgents.yourAgents")}
          hint={t("webAgents.yourAgentsHint")}
        >
          <Connections />
          <Autonomy />
          <AgentList requested={neu === true} />
          <Fold summary={t("webAgents.recentAgents")}>
            <RecentAgentWork />
            <HandoffLog />
          </Fold>
        </Section>
        <Section
          id="agent-settings"
          title={t("webAgents.settings")}
          hint={t("webAgents.settingsHint")}
        >
          <AgentSettings />
        </Section>
      </div>
    </PageColumn>
  );
}
