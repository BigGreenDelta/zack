import { createFileRoute } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { AgentList } from "../../agents/AgentList";
import { ConnectionSnippets, RecentAgentWork } from "../../agents/Connect";
import { PromptHero } from "../../agents/PromptHero";
import { Tokens, tokensQuery } from "../../agents/Tokens";
import { PageColumn, PageHeader } from "../../shell/PageHeader";

export const Route = createFileRoute("/_app/agents")({
  validateSearch: (search: Record<string, unknown>): { neu?: true } =>
    search.neu === true ? { neu: true } : {},
  loader: ({ context }) => context.queryClient.query(tokensQuery()),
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
        <h2 id={id} className="text-eyebrow font-medium text-text-3 uppercase">
          {title}
        </h2>
        {hint && <p className="mt-1 text-meta text-text-2">{hint}</p>}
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
        meta="Ein Prompt, und jeder Agent arbeitet mit Zack."
      />
      <div className="flex flex-col gap-10">
        <PromptHero />
        <Section
          id="my-agents"
          title="Agents"
          hint="Jeder Agent hat ein eigenes Kürzel und eigene Tokens. So siehst du im Verlauf, wer was getan hat."
        >
          <AgentList requested={neu === true} />
        </Section>
        <Section
          id="my-tokens"
          title="Deine Tokens"
          hint="Für die CLI oder Skripte, die als du arbeiten."
        >
          <div className="rounded-card border border-line px-3 py-1.5">
            <Tokens />
          </div>
        </Section>
        <Section id="runner" title="Leichte Aufgaben automatisch starten">
          <div className="rounded-card border border-line p-3 text-body text-text-2">
            <p>
              Melde dich in der CLI mit dem Agent-Token an. Verknüpfe ein
              Projekt mit{" "}
              <code>zack work map &lt;projekt&gt; &lt;repo&gt;</code> und starte
              die Ausführung mit <code>zack work</code>.
            </p>
            <p className="mt-2">
              Weise dem Agent eine leichte Aufgabe zu. Nach der Ausführung
              landet sie bei dir zur Freigabe.
            </p>
            <p className="mt-2">
              Der Agent arbeitet mit den Rechten des lokalen Kontos, das{" "}
              <code>zack work</code> startet. Starte den Runner nur mit einem
              Konto und in Repos, für die das in Ordnung ist.
            </p>
          </div>
        </Section>
        <ConnectionSnippets />
        <Section id="agent-work" title="Zuletzt von Agents">
          <RecentAgentWork />
        </Section>
      </div>
    </PageColumn>
  );
}
