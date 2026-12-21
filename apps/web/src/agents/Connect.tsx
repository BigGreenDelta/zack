import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { describe, type Lookup } from "../history/describe";
import { type PlainKey, slot, useLanguage, useT } from "../i18n";
import { opQuery } from "../lib/api";
import { useTaskIndex } from "../projects/data";
import { useActors, useProjects } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { ActorName } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { IconCheck, IconChevron, IconCopy, IconForward } from "../ui/icons";
import { parseTime } from "../wiki/model";
import { useCopy } from "./copy";

type Snippet = { label: PlainKey; value: string };

const setupPath = "/setup.md";

/**
 * The manual connection lines, read from what `/setup.md` serves, so this
 * page and the agents' playbook never disagree.
 */
export function snippetsFrom(setup: string): Snippet[] {
  const mcp = /(https?:\/\/[^\s)`]+\/mcp)(?![\w/]|\.md)/.exec(setup)?.[1];
  const readonly = /(https?:\/\/[^\s)`]+\/mcp\/readonly)/.exec(setup)?.[1];
  const cli = /(curl -fsSL \S+\/install\.sh \| sh)/.exec(setup)?.[1];
  const powershell = /`(irm [^`]+\/install\.ps1 \| iex)`/.exec(setup)?.[1];
  const connect = /(zack connect --url https?:\/\/[^\s`]+)/.exec(setup)?.[1];
  const skills = /`(ZACK_URL=[^`]+ zack skills install)`/.exec(setup)?.[1];
  return [
    mcp && { label: "webAgents.streamableMcp", value: mcp },
    readonly && { label: "webAgents.readOnlyMcp", value: readonly },
    cli && { label: "webAgents.installMacLinux", value: cli },
    connect && { label: "webAgents.connectAfter", value: connect },
    skills && { label: "webAgents.installSkillOnly", value: skills },
    powershell && { label: "webAgents.installWindows", value: powershell },
  ].filter((s): s is Snippet => Boolean(s));
}

const setupQuery = {
  queryKey: ["setup.md"] as const,
  queryFn: async () => {
    const text = async (response: Response) => {
      if (!response.ok) throw new Error("setup");
      return response.text();
    };
    const pages = await Promise.all([
      fetch("/setup.md").then(text),
      fetch("/setup/mcp.md").then(text),
      fetch("/setup/more.md").then(text),
    ]);
    return snippetsFrom(pages.join("\n"));
  },
  staleTime: Number.POSITIVE_INFINITY,
};

function SnippetRow({ snippet }: { snippet: Snippet }) {
  const t = useT();
  const { copied, copy } = useCopy();
  const label = t(snippet.label);
  return (
    <li className="flex flex-col gap-1.5 py-2">
      <span className="text-meta text-text-2">{label}</span>
      <div className="flex items-center gap-2">
        <code className="well min-w-0 flex-1 overflow-x-auto rounded-[10px] px-3 py-2 font-mono text-[12.5px] whitespace-nowrap text-text">
          {snippet.value}
        </code>
        <Button
          square
          aria-label={
            copied
              ? t("agentsConnect.copied")
              : t("webAgents.copyItem", { label })
          }
          icon={copied ? <IconCheck /> : <IconCopy />}
          onClick={() => void copy(snippet.value)}
        />
      </div>
    </li>
  );
}

/** Remote MCP, read-only MCP and the CLI lines, then the full guide. */
export function ConnectionSnippets() {
  const t = useT();
  const { data: snippets } = useQuery(setupQuery);
  return (
    <ul className="flex flex-col">
      {snippets?.map((snippet) => (
        <SnippetRow key={snippet.label} snippet={snippet} />
      ))}
      <li className="pt-2 text-[12.5px] text-text-2">
        {t("webAgents.fullGuide", { link: slot })
          .split(slot)
          .flatMap((part, index) =>
            index === 0
              ? [part]
              : [
                  <a
                    key="setup"
                    href={setupPath}
                    target="_blank"
                    rel="noreferrer"
                    className="-my-2 inline-block rounded-[4px] py-2 text-text underline decoration-contrast/35 underline-offset-2 outline-none hover-fine:decoration-text focus-visible:outline-solid"
                  >
                    {setupPath}
                  </a>,
                  part,
                ],
          )}
      </li>
    </ul>
  );
}

/**
 * One-click connections for the clients people use most, built from this
 * server's own address: Claude Code (a command), Cursor and VS Code (their
 * install links) and the connector address for chat apps. The client signs
 * in itself (OAuth) and opens the approval page. Code-capable clients get
 * Code Mode (`/mcp/code`), chat connectors the grouped tools (`/mcp`), as in
 * `docs/setup/mcp.md`.
 */
export function mcpLinks(origin: string) {
  const code = `${origin}/mcp/code`;
  return {
    claudeCode: `claude mcp add --transport http zack ${code}`,
    cursor: `cursor://anysphere.cursor-deeplink/mcp/install?name=zack&config=${encodeURIComponent(
      btoa(JSON.stringify({ url: code })),
    )}`,
    vscode: `vscode:mcp/install?${encodeURIComponent(
      JSON.stringify({ name: "zack", type: "http", url: code }),
    )}`,
    connector: `${origin}/mcp`,
  };
}

const pill =
  "press inline-flex h-9 shrink-0 items-center gap-2 rounded-full bg-fill-2 px-3.5 text-meta font-medium text-text outline-none transition-[background-color,transform] duration-150 ease-[var(--ease-out)] select-none hover-fine:bg-fill-3 focus-visible:outline-solid active:bg-fill-1 pointer-coarse:h-11 pointer-coarse:px-4";

function CopyPill({
  label,
  action,
  value,
}: {
  label: string;
  action: string;
  value: string;
}) {
  const t = useT();
  const { copied, copy } = useCopy();
  return (
    <button
      type="button"
      data-sound="press"
      aria-label={copied ? t("agentsConnect.copied") : action}
      title={action}
      onClick={() => void copy(value)}
      className={pill}
    >
      {copied ? (
        <IconCheck size={14} />
      ) : (
        <IconCopy size={14} className="text-text-2" />
      )}
      {label}
    </button>
  );
}

export function QuickConnect() {
  const t = useT();
  // The address this page was served from; the server render has none.
  const [origin, setOrigin] = useState<string | null>(null);
  useEffect(() => setOrigin(window.location.origin), []);
  if (!origin) return null;
  const links = mcpLinks(origin);
  return (
    <div className="flex flex-col gap-2">
      <ul
        aria-label={t("agentsConnect.quickTitle")}
        className="flex flex-wrap gap-2"
      >
        <li>
          <CopyPill
            label={t("agentsConnect.claudeCode")}
            action={t("agentsConnect.claudeCodeAction")}
            value={links.claudeCode}
          />
        </li>
        <li>
          <a
            href={links.cursor}
            title={t("agentsConnect.cursorAction")}
            aria-label={t("agentsConnect.cursorAction")}
            className={pill}
          >
            <IconForward size={14} className="text-text-2" />
            {t("agentsConnect.cursor")}
          </a>
        </li>
        <li>
          <a
            href={links.vscode}
            title={t("agentsConnect.vscodeAction")}
            aria-label={t("agentsConnect.vscodeAction")}
            className={pill}
          >
            <IconForward size={14} className="text-text-2" />
            {t("agentsConnect.vscode")}
          </a>
        </li>
        <li>
          <CopyPill
            label={t("agentsConnect.connectorUrl")}
            action={t("agentsConnect.connectorUrlAction")}
            value={links.connector}
          />
        </li>
      </ul>
      <p className="text-[12.5px] text-text-2">
        {t("agentsConnect.quickHint")}
      </p>
    </div>
  );
}

/**
 * "Andere Wege" inside the prompt card: the one-click connections, then the
 * addresses and commands by hand. Closed by default; the prompt stays first.
 */
export function OtherWays() {
  const t = useT();
  return (
    <details className="group w-full text-left">
      <summary className="press mx-auto flex min-h-10 w-fit cursor-default list-none items-center gap-2 rounded-full px-3 text-meta font-medium text-text-2 outline-none transition-colors duration-150 ease-[var(--ease-out)] select-none hover-fine:text-text focus-visible:outline-solid pointer-coarse:min-h-11 [&::-webkit-details-marker]:hidden">
        <IconChevron
          size={12}
          className="transition-transform duration-150 ease-[var(--ease-out)] group-open:rotate-90"
        />
        {t("agentsConnect.otherWays")}
      </summary>
      <div className="mt-3 flex flex-col gap-4 border-t border-line pt-4">
        <QuickConnect />
        <div className="flex flex-col gap-1">
          <h3 className="text-eyebrow font-semibold text-text-3">
            {t("webAgents.manualConnect")}
          </h3>
          <ConnectionSnippets />
        </div>
      </div>
    </details>
  );
}

/** The last few things agents did, with a link to the full history. */
export function RecentAgentWork() {
  const t = useT();
  const language = useLanguage();
  const { byId } = useActors();
  const { byId: projects } = useProjects();
  const tasks = useTaskIndex();
  const { data: recent } = useQuery(
    opQuery("history.list", { agentsOnly: true, limit: 6 }),
  );
  const lookup: Lookup = {
    task: (id) => (typeof id === "string" ? tasks.get(id) : undefined),
    project: (id) => (typeof id === "string" ? projects.get(id) : undefined),
    actor: (id) => (typeof id === "string" ? byId.get(id) : undefined),
    event: (id) => recent?.find((event) => event.id === id),
  };
  return (
    <div className="flex flex-col">
      {recent?.length === 0 && (
        <p className="py-3 text-meta text-text-2">
          {t("webAgents.noActivity")}
        </p>
      )}
      <ul className="flex flex-col">
        {recent?.map((event) => {
          const actor = event.actorId ? byId.get(event.actorId) : undefined;
          return (
            <li
              key={event.id}
              className="relative flex min-h-10 items-center gap-3 py-1.5 pl-3.5 before:absolute before:inset-y-1.5 before:left-0 before:w-0.5 before:rounded-full before:[background:var(--schimmer-line)]"
            >
              <span className="min-w-0 flex-1 truncate text-meta text-text">
                {actor ? (
                  <ActorName actor={actor} className="mr-1.5 text-text-2" />
                ) : (
                  <span className="mr-1.5 font-mono text-text-2">
                    {event.actor}
                  </span>
                )}
                {describe(event, lookup, language).text}
              </span>
              <span
                className="shrink-0 text-[12px] text-text-3"
                suppressHydrationWarning
              >
                {timeAgo(
                  new Date(parseTime(event.at)).toISOString(),
                  undefined,
                  language,
                )}
              </span>
            </li>
          );
        })}
      </ul>
      <Link
        to="/verlauf"
        search={{ agents: true }}
        className="mt-2 self-start rounded-control text-meta text-text-2 underline decoration-contrast/25 underline-offset-2 outline-none hover-fine:decoration-text-2 focus-visible:outline-solid"
      >
        {t("webAgents.allHistory")}
      </Link>
    </div>
  );
}
