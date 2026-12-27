import { useT } from "../i18n";
import { useOpenTask } from "../shell/shell-state";
import { useTaskKeyLookup } from "../tasks/key-index";
import type { InboxItem } from "./model";

const link =
  "press min-h-9 rounded-control px-2 text-meta font-semibold outline-none focus-visible:outline-2 focus-visible:outline-strom";

/**
 * The tasks of a bundled card (a batch of drafts, one sender's assignments)
 * in its details: a box each, and a way to open every one.
 */
export function PickList({
  rows,
  ticked,
  hint,
  sub,
  onPick,
}: {
  rows: InboxItem[];
  ticked: ReadonlySet<string>;
  hint: string;
  /** The quiet line under a task. */
  sub: (row: InboxItem) => string;
  /** The row ids ticked from now on. */
  onPick: (ids: string[]) => void;
}) {
  const keyFor = useTaskKeyLookup();
  const t = useT();
  const openTask = useOpenTask();
  const toggle = (id: string) =>
    onPick(
      ticked.has(id)
        ? [...ticked].filter((other) => other !== id)
        : [...ticked, id],
    );
  return (
    <div className="grid gap-2">
      <p className="text-meta text-text-2">{hint}</p>
      <div className="flex gap-2">
        <button
          type="button"
          className={`${link} text-strom`}
          onClick={() => onPick(rows.map((row) => row.id))}
        >
          {t("webInbox.selectAll")}
        </button>
        <button
          type="button"
          className={`${link} text-text-2`}
          onClick={() => onPick([])}
        >
          {t("webInbox.selectNone")}
        </button>
      </div>
      <ul className="grid">
        {rows.map((row) => (
          <li
            key={row.id}
            className="flex min-h-11 items-center gap-2 border-t border-line/60 first:border-t-0"
          >
            <label className="flex min-w-0 flex-1 items-center gap-2 py-1.5">
              <input
                type="checkbox"
                data-inbox-choice
                checked={ticked.has(row.id)}
                onChange={() => toggle(row.id)}
              />
              <span className="min-w-0">
                <span className="block text-[15px] leading-5 text-text">
                  {row.title}
                </span>
                <span className="block truncate text-meta text-text-2">
                  {sub(row)}
                </span>
              </span>
            </label>
            {row.task != null && (
              <button
                type="button"
                className={`${link} shrink-0 text-text-2`}
                onClick={() => openTask(row.task as number)}
              >
                {t("webInbox.open")} · {keyFor(row.task)}
              </button>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
