import type { ReactNode } from "react";
import { type PlainKey, slot, useT } from "../i18n";
import { useShell } from "../shell/shell-state";
import { Dialog } from "../ui/Dialog";
import { Kbd } from "../ui/Kbd";
import { type ShortcutId, shortcuts } from "./shortcuts";

const groups = ["general", "list", "task", "inbox"] as const;

const groupKey: Record<(typeof groups)[number], PlainKey> = {
  general: "webKeyboard.groupGeneral",
  list: "webKeyboard.groupList",
  task: "webKeyboard.groupTask",
  inbox: "webKeyboard.groupInbox",
};

/** The keys for every day; `help` in the registry picks them. */
const ids = (Object.keys(shortcuts) as ShortcutId[]).filter(
  (id) => "help" in shortcuts[id],
);

const row =
  "flex min-h-[34px] items-center gap-3 border-b border-line text-[14.5px] last:border-0";

/** Splits a message at its slots and puts an element in each. */
function fill(text: string, parts: Record<string, ReactNode>) {
  return text.split(slot).map((part, index) =>
    part in parts ? (
      <span key={part}>{parts[part]}</span>
    ) : (
      // biome-ignore lint/suspicious/noArrayIndexKey: static template fragments
      <span key={index}>{part}</span>
    ),
  );
}

/**
 * The keys a person uses every day, on one page. Every other key works as
 * before and is shown next to its command: in menus, tooltips and ⌘K.
 */
export function HelpOverlay() {
  const t = useT();
  const { helpOpen, setHelpOpen } = useShell();
  const mark = (name: string) => `${slot}${name}${slot}`;

  return (
    <Dialog
      open={helpOpen}
      onOpenChange={setHelpOpen}
      title={t("shell.shortcuts")}
      animated={false}
      className="max-h-[min(80vh,calc(100dvh-var(--safe-top)-24px))] w-[min(520px,calc(100vw-32px))] pb-4"
    >
      <div className="flex flex-col gap-4 px-6 pt-1">
        {groups.map((group) => (
          <section key={group} aria-labelledby={`help-${group}`}>
            <h3
              id={`help-${group}`}
              className="pb-1 text-eyebrow font-semibold text-text-3"
            >
              {t(groupKey[group])}
            </h3>
            <dl className="flex flex-col">
              {ids
                .filter((id) => shortcuts[id].group === group)
                .map((id) => (
                  <div key={id} className={row}>
                    <dt className="flex-1 font-medium text-text">
                      {t(shortcuts[id].label)}
                    </dt>
                    <dd>
                      <Kbd shortcut={id} all />
                    </dd>
                  </div>
                ))}
              {group === "general" && (
                <div className={row}>
                  <dt className="flex-1 font-medium text-text">
                    {t("webShell.helpJump")}
                  </dt>
                  <dd className="flex items-center gap-1.5 text-meta text-text-2">
                    <Kbd keys={["G"]} />
                    {t("webShell.helpJumpLetter")}
                  </dd>
                </div>
              )}
            </dl>
            {group === "task" && (
              <p className="pt-2 text-meta text-text-2">
                {fill(
                  t("webKeyboard.helpFooter", {
                    approve: mark("approve"),
                    discard: mark("discard"),
                  }),
                  {
                    approve: <Kbd shortcut="task.assign" />,
                    discard: <Kbd shortcut="task.done" />,
                  },
                )}
              </p>
            )}
          </section>
        ))}
        <p className="border-t border-line pt-3 text-meta text-text-2">
          {fill(t("webShell.helpEveryKey", { key: mark("key") }), {
            key: <Kbd shortcut="palette" />,
          })}
        </p>
      </div>
    </Dialog>
  );
}
