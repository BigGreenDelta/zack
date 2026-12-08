import { useAreaOn, usePlaceVisible } from "../shell/areas";
import { allNav } from "../shell/nav";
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
  "Projekte und Agents",
] as const;
const ids = Object.keys(shortcuts) as ShortcutId[];

/** `?`: every shortcut, read from the registry, grouped. */
export function HelpOverlay() {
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

  return (
    <Dialog
      open={helpOpen}
      onOpenChange={setHelpOpen}
      title="Tastenkürzel"
      animated={false}
      className="max-h-[min(80vh,calc(100dvh-var(--safe-top)-24px))] w-[min(760px,calc(100vw-32px))] pb-6"
    >
      <div className="grid gap-x-10 gap-y-6 px-6 pt-5 sm:grid-cols-2">
        {groups
          .filter((group) => wiki || group !== "Wiki")
          .map((group) => (
            <section key={group} aria-labelledby={`help-${group}`}>
              <h3
                id={`help-${group}`}
                className="pb-1 text-eyebrow font-semibold text-text-3"
              >
                {group}
              </h3>
              <dl className="flex flex-col">
                {keys
                  .filter((id) => shortcuts[id].group === group)
                  .map((id) => (
                    <div
                      key={id}
                      className="flex min-h-[34px] items-center gap-3 border-b border-line text-[14.5px] last:border-0"
                    >
                      <dt className="flex-1 font-medium text-text">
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
      <p className="px-6 pt-5 text-meta text-text-2">
        Bei Entwürfen: <Kbd keys={["A"]} /> freigeben, <Kbd keys={["X"]} />{" "}
        verwerfen. Kürzel greifen nie, während du tippst.
      </p>
    </Dialog>
  );
}
