import { useBlocker } from "@tanstack/react-router";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { useLanguage, useT } from "../../i18n";
import { errorText } from "../../lib/api";
import { cx } from "../../ui/cx";
import { FieldMessage, Textarea } from "../../ui/Input";
import { toast } from "../../ui/Toast";

/**
 * What a key does in a field edited in place. Escape leaves the field like a
 * click elsewhere, so what was typed is saved, never thrown away; a second
 * Escape then closes the panel. Enter leaves the title, Ctrl/Cmd+Enter the
 * description.
 */
export function inlineKey(
  event: { key: string; metaKey: boolean; ctrlKey: boolean },
  multiline: boolean,
) {
  if (event.key === "Escape") return "leave";
  if (event.key === "Enter" && (!multiline || event.metaKey || event.ctrlKey))
    return "leave";
  return null;
}

/** The text to save on leaving, or null when there is nothing to save. */
export function pendingText(
  text: string,
  start: string,
  value: string,
  multiline: boolean,
) {
  const next = multiline ? text.trim() : text.replace(/\s+/g, " ").trim();
  if (text === start || next === value.trim()) return null;
  if (!multiline && !next) return null;
  return next;
}

/**
 * Leaving the field. It stays in editing until the save is through: the
 * panel's optimistic text is rolled back when a save fails, and a field out
 * of editing would then show the old text instead of the typed one.
 * Returns why the save failed, or null.
 */
export async function leaveField(
  next: string | null,
  commit: (text: string) => Promise<unknown>,
  setEditing: (editing: boolean) => void,
) {
  if (next !== null) {
    try {
      await commit(next);
    } catch (failure) {
      return failure;
    }
  }
  setEditing(false);
  return null;
}

/**
 * Before the panel closes: wait for a save that is on its way, then save
 * what is still pending. A failure comes back so the caller can stay.
 */
export async function settleDraft(
  inFlight: Promise<unknown> | null,
  pendingNow: () => string | null,
  save: (text: string) => Promise<unknown>,
): Promise<{ saved: true } | { saved: false; failure: unknown }> {
  try {
    // A failed save on its way is the answer; it is not sent again here.
    if (inFlight) await inFlight;
    const next = pendingNow();
    if (next !== null) await save(next);
    return { saved: true };
  } catch (failure) {
    return { saved: false, failure };
  }
}

/**
 * Text edited in place. Saves on leaving the field: blur, Escape, Enter
 * (title) or Ctrl+Enter (body). A server error (e.g. a text limit) stays
 * inline under the field until the text changes. Typed text is never lost:
 * while it is not saved (a save failed, or is still on its way and then
 * fails), the panel does not close and says why, like a wiki page.
 */
export function InlineText({
  value,
  onSave,
  placeholder,
  multiline = false,
  label,
  className,
}: {
  value: string;
  onSave: (next: string) => Promise<unknown>;
  placeholder: string;
  multiline?: boolean;
  label: string;
  className?: string;
}) {
  const language = useLanguage();
  const t = useT();
  const [draft, setDraft] = useState(value);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);
  const editStart = useRef(value);
  useEffect(() => {
    if (!editing) setDraft(value);
  }, [value, editing]);

  const field = useRef<HTMLTextAreaElement>(null);
  const saving = useRef<Promise<unknown> | null>(null);
  const lastSaved = useRef<string | null>(null);
  const pending = (text: string) =>
    pendingText(text, editStart.current, lastSaved.current ?? value, multiline);
  const commit = (text: string) => {
    const run = onSave(text).then(() => {
      lastSaved.current = text;
    });
    saving.current = run;
    run
      .finally(() => {
        if (saving.current === run) saving.current = null;
      })
      .catch(() => {});
    return run;
  };
  // What a blocked close reads: the newest text, not this render's.
  const live = useRef({ draft, pending, commit });
  live.current = { draft, pending, commit };
  useBlocker({
    shouldBlockFn: async () => {
      const result = await settleDraft(
        saving.current,
        () => live.current.pending(live.current.draft),
        live.current.commit,
      );
      if (result.saved) return false;
      const reason = errorText(result.failure, language);
      setEditing(true);
      setError(reason);
      toast.error(t("webTasks.notSavedStaysOpen", { reason }));
      field.current?.focus();
      return true;
    },
    enableBeforeUnload: () =>
      saving.current !== null ||
      live.current.pending(live.current.draft) !== null,
  });
  // Leaving the panel (another task, browser back) unmounts the field
  // without a blur; whatever was typed is saved like on blur.
  const unsaved = useRef<() => void>(() => {});
  unsaved.current = () => {
    const next = editing && !saving.current ? pending(draft) : null;
    if (next !== null) void onSave(next).catch(() => {});
  };
  useEffect(() => () => unsaved.current(), []);

  const save = async () => {
    const next = pending(draft);
    if (next === null && !multiline && !draft.replace(/\s+/g, " ").trim())
      setDraft(value);
    const failure = await leaveField(next, commit, setEditing);
    setError(failure === null ? null : errorText(failure, language));
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (
      event.nativeEvent.isComposing ||
      inlineKey(event, multiline) !== "leave"
    )
      return;
    // The first Escape only leaves the field; the panel stays open.
    if (event.key === "Escape") event.stopPropagation();
    else event.preventDefault();
    event.currentTarget.blur();
  };

  const id = `${label.replace(/\W/g, "")}-error`;
  return (
    <div>
      <Textarea
        ref={field}
        bare
        data-own-size={multiline ? undefined : ""}
        aria-label={label}
        aria-invalid={!!error}
        aria-describedby={error ? id : undefined}
        placeholder={placeholder}
        value={draft}
        onFocus={() => {
          if (!editing) {
            editStart.current = draft;
            lastSaved.current = null;
          }
          setEditing(true);
        }}
        onChange={(event) => {
          setDraft(event.target.value);
          setError(null);
        }}
        onBlur={save}
        onKeyDown={onKeyDown}
        className={cx(
          "-mx-2 w-[calc(100%+16px)] rounded-control px-2 py-1 transition-colors duration-150 hover-fine:bg-fill-1 focus:bg-fill-1",
          className,
        )}
      />
      <FieldMessage id={id}>{error}</FieldMessage>
    </div>
  );
}
