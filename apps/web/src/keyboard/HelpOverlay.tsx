import { type PlainKey, slot, useT } from "../i18n";
import { useAreaOn, usePlaceVisible } from "../shell/areas";
import { allNav } from "../shell/nav";
import { useShell } from "../shell/shell-state";
import { Dialog } from "../ui/Dialog";
import { Kbd } from "../ui/Kbd";
import { type ShortcutId, shortcuts } from "./shortcuts";

const groups = [
  "general",
  "navigation",
  "list",
  "task",
  "inbox",
  "wiki",
  "projectsAgents",
] as const;

const groupKey: Record<(typeof groups)[number], PlainKey> = {
  general: "webKeyboard.groupGeneral",
  navigation: "webKeyboard.groupNavigation",
  list: "webKeyboard.groupList",
  task: "webKeyboard.groupTask",
  inbox: "webKeyboard.groupInbox",
  wiki: "webKeyboard.groupWiki",
  projectsAgents: "webKeyboard.groupProjectsAgents",
};

const ids = Object.keys(shortcuts) as ShortcutId[];

/** Global keyboard help. Selection actions show their shortcuts in the task menu. */
export function HelpOverlay() {
  const t = useT();
  const { helpOpen, setHelpOpen } = useShell();
  const visible = usePlaceVisible();
  const time = useAreaOn("time");
  const wiki = useAreaOn("wiki");
  const ideas = useAreaOn("ideas");
  const hidden = new Set(
    allNav.filter((item) => !visible(item.to)).map((item) => item.shortcut),
  );
  const keys = ids.filter(
    (id) =>
      !hidden.has(id) &&
      (time || id !== "time.toggle") &&
      (ideas || id !== "idea.new") &&
      (wiki || !id.startsWith("wiki.")),
  );

  const footerParts = t("webKeyboard.helpFooter", {
    approve: `${slot}approve${slot}`,
    discard: `${slot}discard${slot}`,
  }).split(slot);

  return (
    <Dialog
      open={helpOpen}
      onOpenChange={setHelpOpen}
      title={t("shell.shortcuts")}
      animated={false}
      className="max-h-[min(80vh,calc(100dvh-var(--safe-top)-24px))] w-[min(520px,calc(100vw-32px))] pb-4"
    >
      <div className="divide-y divide-line px-6">
        {groups
          .filter((group) => wiki || group !== "wiki")
          .map((group) => (
            <details key={group} open={group === "general"}>
              <summary className="cursor-pointer select-none py-3 text-title font-medium text-text">
                {t(groupKey[group])}
              </summary>
              <dl className="flex flex-col">
                {keys
                  .filter((id) => shortcuts[id].group === group)
                  .map((id) => (
                    <div
                      key={id}
                      className="flex min-h-[34px] items-center gap-3 border-b border-line text-[14.5px] last:border-0"
                    >
                      <dt className="flex-1 font-medium text-text">
                        {t(shortcuts[id].label)}
                      </dt>
                      <dd>
                        <Kbd shortcut={id} all />
                      </dd>
                    </div>
                  ))}
              </dl>
              {group === "task" && (
                <p className="py-3 text-meta text-text-2">
                  {footerParts.map((part, index) =>
                    part === "approve" ? (
                      <Kbd key="approve" keys={["A"]} />
                    ) : part === "discard" ? (
                      <Kbd key="discard" keys={["X"]} />
                    ) : (
                      // biome-ignore lint/suspicious/noArrayIndexKey: static template fragments
                      <span key={index}>{part}</span>
                    ),
                  )}
                </p>
              )}
            </details>
          ))}
      </div>
    </Dialog>
  );
}
