import { Link } from "@tanstack/react-router";
import { type KeyboardEvent, useState } from "react";
import { IconClose, IconPlus } from "../../ui/icons";
import { useTaskActions } from "../actions";
import type { TaskCard } from "../model";

/**
 * Free tags on a task: each links to the Alle list filtered by it, × removes
 * it, "Tag" adds one. Agents and the CLI set them too.
 */
export function TaskTags({
  task,
  readOnly = false,
}: {
  task: TaskCard;
  readOnly?: boolean;
}) {
  const actions = useTaskActions();
  const [adding, setAdding] = useState(false);
  const [draft, setDraft] = useState("");
  const tags = task.tags ?? [];
  const save = (next: string[]) =>
    void actions.update(task, { tags: next }, { undoLabel: "Tags geändert" });
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Escape") {
      event.stopPropagation();
      setAdding(false);
      setDraft("");
    }
    if (event.key !== "Enter") return;
    event.preventDefault();
    const tag = draft.trim();
    if (tag && !tags.includes(tag)) save([...tags, tag]);
    setDraft("");
    setAdding(false);
  };
  if (readOnly && tags.length === 0) return null;
  return (
    <div className="-mt-3 flex flex-wrap items-center gap-1.5 text-meta">
      {tags.map((tag) => (
        <span
          key={tag}
          className="flex h-7 items-center rounded-full bg-fill-1 pl-2.5 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)]"
        >
          <Link
            to="/alle"
            search={{ tag }}
            className="max-w-48 truncate rounded-[4px] outline-none hover-fine:text-text focus-visible:outline-solid"
            title={`Alle Aufgaben mit „${tag}“`}
          >
            #{tag}
          </Link>
          {readOnly ? (
            <span className="w-2.5" />
          ) : (
            <button
              type="button"
              aria-label={`Tag ${tag} entfernen`}
              onClick={() => save(tags.filter((t) => t !== tag))}
              className="grid size-7 place-items-center rounded-full text-text-3 outline-none hover-fine:text-text focus-visible:outline-solid"
            >
              <IconClose size={12} />
            </button>
          )}
        </span>
      ))}
      {!readOnly &&
        (adding ? (
          <input
            // biome-ignore lint/a11y/noAutofocus: opened on purpose by the user
            autoFocus
            aria-label="Neuer Tag"
            value={draft}
            maxLength={60}
            onChange={(event) => setDraft(event.target.value)}
            onKeyDown={onKeyDown}
            onBlur={() => {
              setAdding(false);
              setDraft("");
            }}
            placeholder="Tag, dann Enter"
            className="h-7 w-36 rounded-full bg-fill-1 px-2.5 text-text outline-none shadow-[inset_0_0_0_1px_var(--color-line-strong)] placeholder:text-text-3"
          />
        ) : (
          <button
            type="button"
            onClick={() => setAdding(true)}
            className="flex h-7 items-center gap-1 rounded-full px-2 text-text-3 outline-none hover-fine:text-text focus-visible:outline-solid"
          >
            <IconPlus size={12} />
            Tag
          </button>
        ))}
    </div>
  );
}
