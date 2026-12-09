import { createFileRoute } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { AgentList, allAgentsQuery } from "../../agents/AgentList";
import { Autonomy } from "../../agents/Autonomy";
import { BackgroundAi } from "../../agents/BackgroundAi";
import { ConnectionSnippets, RecentAgentWork } from "../../agents/Connect";
import { Connections } from "../../agents/Connections";
import { PromptHero, promptQuery } from "../../agents/PromptHero";
import { Tokens, tokensQuery } from "../../agents/Tokens";
import { WorkerList } from "../../agents/Workers";
import { HandoffLog } from "../../inbox/RequestCards";
import { useAreaOn } from "../../shell/areas";
import { useMe } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";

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
  head: () => ({ meta: [{ title: "Agents · Zack" }] }),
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
      <div className="px-1">
        <h2 id={id} className="text-title font-semibold text-text">
          {title}
        </h2>
        {hint && <p className="mt-0.5 text-meta text-text-2">{hint}</p>}
      </div>
      {children}
    </section>
  );
}

/** `/agents`: the onboarding handshake, agents and their tokens, recent agent work. */
function Agents() {
  const { neu } = Route.useSearch();
  const runner = useAreaOn("runner");
  const me = useMe();
  return (
    <PageColumn>
      <PageHeader
        title="Agents"
        meta="Ein Prompt, und jeder Agent arbeitet mit Zack."
      />
      <div className="flex flex-col gap-10">
        <PromptHero />
        <Section
          id="my-agents"
          title="Deine Agents"
          hint="Was du verbunden hast und was sie dürfen. Trennen wirkt sofort."
        >
          <Connections />
          <Autonomy />
          <AgentList requested={neu === true} />
        </Section>
        <Section id="agent-work" title="Zuletzt von Agents">
          <RecentAgentWork />
          <HandoffLog />
        </Section>
        <details className="group flex flex-col gap-3">
          <summary className="cursor-pointer rounded-control px-1 py-2 text-title font-semibold text-text outline-none focus-visible:outline-2 focus-visible:outline-strom">
            Erweitert
            <span className="ml-2 text-meta font-normal text-text-2">
              Tokens für Skripte, Rechner für Agent-Aufgaben, Anschlüsse von
              Hand
            </span>
          </summary>
          <div className="mt-3 flex flex-col gap-10">
            <Section
              id="my-tokens"
              title="Deine Tokens"
              hint="Für Skripte, die als du arbeiten. Agents verbindest du mit dem Prompt oben."
            >
              <div className="glass-tile rounded-[18px] px-4 py-2">
                <Tokens />
              </div>
            </Section>
            {runner && (
              <Section id="runner" title="Rechner für Agent-Aufgaben">
                <WorkerList />
              </Section>
            )}
            {me.role === "owner" && (
              <Section
                id="background-ai"
                title="KI im Hintergrund"
                hint="Was Zacks eigene Auswertungen diesen Monat kosten. Ist das Budget aufgebraucht, übernimmt ein Agent."
              >
                <BackgroundAi />
              </Section>
            )}
            <ConnectionSnippets />
          </div>
        </details>
      </div>
    </PageColumn>
  );
}
