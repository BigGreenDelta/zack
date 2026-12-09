import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { useLanguage } from "../../i18n";
import { errorText } from "../../lib/api";
import { cx } from "../../ui/cx";
import { FieldMessage, Textarea } from "../../ui/Input";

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
 * Text edited in place. Saves on leaving the field: blur, Escape, Enter
 * (title) or Ctrl+Enter (body). A server error (e.g. a text limit) stays
 * inline under the field until the text changes.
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
  const [draft, setDraft] = useState(value);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);
  const editStart = useRef(value);
  useEffect(() => {
    if (!editing) setDraft(value);
  }, [value, editing]);

  const pending = (text: string) =>
    pendingText(text, editStart.current, value, multiline);
  // Leaving the panel (another task, browser back) unmounts the field
  // without a blur; whatever was typed is saved like on blur.
  const unsaved = useRef<() => void>(() => {});
  unsaved.current = () => {
    const next = editing ? pending(draft) : null;
    if (next !== null) void onSave(next).catch(() => {});
  };
  useEffect(() => () => unsaved.current(), []);

  const save = async () => {
    setEditing(false);
    const next = pending(draft);
    if (next === null) {
      if (!multiline && !draft.replace(/\s+/g, " ").trim()) setDraft(value);
      return;
    }
    try {
      await onSave(next);
      setError(null);
    } catch (failure) {
      setEditing(true);
      setError(errorText(failure, language));
    }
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
        bare
        data-own-size={multiline ? undefined : ""}
        aria-label={label}
        aria-invalid={!!error}
        aria-describedby={error ? id : undefined}
        placeholder={placeholder}
        value={draft}
        onFocus={() => {
          if (!editing) editStart.current = draft;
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
