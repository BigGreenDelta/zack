import { useLocation } from "@tanstack/react-router";
import { useEffect, useId, useState } from "react";
import { backgroundAiHash } from "../agent-rules/AgentRules";
import { keepInSight } from "../agent-rules/keep-in-sight";
import { type PlainKey, useT } from "../i18n";
import { useAreaOn } from "../shell/areas";
import { useMe } from "../shell/data";
import { PageTabs } from "../ui/PageTabs";
import { BackgroundAi } from "./BackgroundAi";
import { Tokens } from "./Tokens";
import { WorkerList } from "./Workers";

type Tab = "tokens" | "machines" | "background";

const tabs: { id: Tab; label: PlainKey; hint: PlainKey }[] = [
  {
    id: "tokens",
    label: "webAgents.settingsTokens",
    hint: "webAgents.yourTokensHint",
  },
  {
    id: "machines",
    label: "webAgents.settingsMachines",
    hint: "webAgents.machines",
  },
  {
    id: "background",
    label: "webAgents.backgroundAi",
    hint: "webAgents.backgroundAiHelp",
  },
];

/**
 * What is set up once and rarely touched: tokens for scripts, the machines
 * that run agent tasks (with the runner area) and, for the owner, the
 * background AI budget. One section, one tab at a time.
 */
export function AgentSettings() {
  const t = useT();
  const me = useMe();
  const runner = useAreaOn("runner");
  const base = useId();
  const shown = tabs.filter(
    (tab) =>
      (tab.id !== "machines" || runner) &&
      (tab.id !== "background" || me.role === "owner"),
  );
  const [chosen, setChosen] = useState<Tab>("tokens");
  // Opened from the workspace settings: this tab, in sight.
  const linked = useLocation({
    select: ({ hash }) => hash === backgroundAiHash,
  });
  useEffect(() => {
    if (!linked) return;
    setChosen("background");
    return keepInSight(backgroundAiHash);
  }, [linked]);
  const tab = shown.find((item) => item.id === chosen) ?? shown[0];
  return (
    <div id={backgroundAiHash} className="flex scroll-mt-24 flex-col gap-3">
      {shown.length > 1 && (
        <PageTabs
          label={t("webAgents.settings")}
          tabs={shown.map(({ id, label }) => ({ id, label: t(label) }))}
          value={tab.id}
          onChange={setChosen}
        />
      )}
      <div
        role={shown.length > 1 ? "tabpanel" : undefined}
        id={`${base}-panel`}
        className="flex flex-col gap-3"
      >
        <p className="text-meta text-text-2">{t(tab.hint)}</p>
        {tab.id === "tokens" && (
          <div className="glass-tile rounded-[18px] px-4 py-2">
            <Tokens />
          </div>
        )}
        {tab.id === "machines" && <WorkerList />}
        {tab.id === "background" && <BackgroundAi />}
      </div>
    </div>
  );
}
