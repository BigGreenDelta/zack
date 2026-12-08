import { createFileRoute } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { AgentList, allAgentsQuery } from "../../agents/AgentList";
import { Autonomy } from "../../agents/Autonomy";
import { ConnectionSnippets, RecentAgentWork } from "../../agents/Connect";
import { Connections } from "../../agents/Connections";
import { PromptHero, promptQuery } from "../../agents/PromptHero";
import { Tokens, tokensQuery } from "../../agents/Tokens";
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

function Code({ children }: { children: ReactNode }) {
  return (
    <code className="rounded-[7px] bg-well px-1.5 py-0.5 font-mono text-[0.86em] whitespace-nowrap text-text shadow-[inset_0_0_0_1px_var(--color-line)] max-sm:whitespace-normal">
      {children}
    </code>
  );
}

function Step({ n, children }: { n: number; children: ReactNode }) {
  return (
    <li className="flex gap-3 py-3">
      <span
        aria-hidden="true"
        className="tabular mt-px grid size-[22px] shrink-0 place-items-center rounded-full bg-fill-2 text-[12px] font-semibold text-text"
      >
        {n}
      </span>
      <span className="min-w-0 leading-[23px]">{children}</span>
    </li>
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
        <Section
          id="runner"
          title="Leichte Aufgaben automatisch starten"
          hint="Ein Runner auf deinem Rechner nimmt dem Agent zugewiesene Aufgaben und führt sie aus."
        >
          <div className="glass-tile rounded-[18px] px-4 py-1.5 text-body text-text-2">
            <ol className="flex flex-col divide-y divide-line">
              <Step n={1}>
                Verbinde den Agent mit dem Prompt oben (
                <Code>zack connect</Code>).
              </Step>
              <Step n={2}>
                Verknüpfe ein Projekt mit{" "}
                <Code>zack work map &lt;projekt&gt; &lt;repo&gt;</Code> und
                starte die Ausführung mit <Code>zack work</Code>.
              </Step>
              <Step n={3}>
                Weise dem Agent eine leichte Aufgabe zu. Nach der Ausführung
                landet sie bei dir zur Freigabe.
              </Step>
            </ol>
          </div>
          <p className="px-1 text-meta text-text-2">
            Der Agent arbeitet mit den Rechten des lokalen Kontos, das{" "}
            <Code>zack work</Code> startet. Starte den Runner nur mit einem
            Konto und in Repos, für die das in Ordnung ist.
          </p>
        </Section>
        <ConnectionSnippets />
        <Section id="agent-work" title="Zuletzt von Agents">
          <RecentAgentWork />
        </Section>
      </div>
    </PageColumn>
  );
}
