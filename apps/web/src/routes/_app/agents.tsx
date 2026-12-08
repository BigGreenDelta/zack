import { createFileRoute } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { AgentList, allAgentsQuery } from "../../agents/AgentList";
import { Autonomy } from "../../agents/Autonomy";
import { ConnectionSnippets, RecentAgentWork } from "../../agents/Connect";
import { Connections } from "../../agents/Connections";
import { PromptHero, promptQuery } from "../../agents/PromptHero";
import { Tokens, tokensQuery } from "../../agents/Tokens";
import { WorkerList } from "../../agents/Workers";
import { HandoffLog } from "../../inbox/RequestCards";
import { PageColumn, PageHeader } from "../../shell/PageHeader";

export const Route = createFileRoute("/_app/agents")({
  validateSearch: (search: Record<string, unknown>): { neu?: true } =>
    search.neu === true ? { neu: true } : {},
  loader: ({ context }) =>
    Promise.all([
      context.queryClient.query(tokensQuery()),
      context.queryClient.query(allAgentsQuery),
      context.queryClient.query(promptQuery).catch(() => null),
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
  return (
    <PageColumn>
      <PageHeader
        title="Agents"
        meta="Ein Link, und jeder Agent arbeitet mit Zack."
      />
      <div className="flex flex-col gap-10">
        <PromptHero />
        <Section
          id="connected"
          title="Verbunden"
          hint="Was du bestätigt hast. Trennen wirkt sofort."
        >
          <Connections />
        </Section>
        <Section
          id="my-agents"
          title="Agents"
          hint="Jeder Agent hat ein eigenes Kürzel. So siehst du im Verlauf, wer was getan hat. Tokens brauchst du nur noch für Skripte."
        >
          <Autonomy />
          <AgentList requested={neu === true} />
        </Section>
        <Section id="agent-handoffs" title="Übergaben">
          <HandoffLog />
        </Section>
        <Section
          id="my-tokens"
          title="Deine Tokens"
          hint="Für Skripte, die als du arbeiten. Agents verbindest du besser mit dem Prompt oben."
        >
          <div className="glass-tile rounded-[18px] px-4 py-2">
            <Tokens />
          </div>
        </Section>
        <Section id="runner" title="Rechner für Agent-Aufgaben">
          <WorkerList />
        </Section>
        <ConnectionSnippets />
        <Section id="agent-work" title="Zuletzt von Agents">
          <RecentAgentWork />
        </Section>
      </div>
    </PageColumn>
  );
}
