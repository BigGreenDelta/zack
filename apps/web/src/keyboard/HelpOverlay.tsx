import { useShell } from "../shell/shell-state";
import { Dialog } from "../ui/Dialog";
import { Kbd } from "../ui/Kbd";
import { type ShortcutId, shortcuts } from "./shortcuts";

const groups = [
  "Allgemein",
  "Navigation",
  "Liste",
  "Aufgabe",
  "Inbox",
  "Wiki",
] as const;
const ids = Object.keys(shortcuts) as ShortcutId[];

/** `?`: every shortcut, read from the registry, grouped. */
export function HelpOverlay() {
  const { helpOpen, setHelpOpen } = useShell();
  return (
    <Dialog
      open={helpOpen}
      onOpenChange={setHelpOpen}
      title="Tastenkürzel"
      animated={false}
      className="max-h-[80vh] w-[min(720px,calc(100vw-32px))] overflow-y-auto pb-5"
    >
      <div className="grid gap-x-8 gap-y-5 px-5 pt-4 sm:grid-cols-2">
        {groups.map((group) => (
          <section key={group} aria-labelledby={`help-${group}`}>
            <h3
              id={`help-${group}`}
              className="pb-1.5 text-eyebrow font-medium uppercase text-text-3"
            >
              {group}
            </h3>
            <dl className="flex flex-col">
              {ids
                .filter((id) => shortcuts[id].group === group)
                .map((id) => (
                  <div
                    key={id}
                    className="flex min-h-8 items-center gap-3 border-b border-line text-meta last:border-0"
                  >
                    <dt className="flex-1 text-text-2">
                      {shortcuts[id].label}
                    </dt>
                    <dd>
                      <Kbd shortcut={id} all />
                    </dd>
                  </div>
                ))}
            </dl>
          </section>
        ))}
      </div>
      <p className="px-5 pt-4 text-meta text-text-3">
        Bei Entwürfen: <Kbd keys={["A"]} /> freigeben, <Kbd keys={["X"]} />{" "}
        verwerfen. Kürzel greifen nie, während du tippst.
      </p>
    </Dialog>
  );
}
