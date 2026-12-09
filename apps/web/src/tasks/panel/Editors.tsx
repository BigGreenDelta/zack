import { onlineManager } from "@tanstack/react-query";
import { useBlocker } from "@tanstack/react-router";
import {
  type FocusEvent,
  type KeyboardEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { useLanguage, useT } from "../../i18n";
import { ApiError, errorText } from "../../lib/api";
import { Button } from "../../ui/Button";
import { cx } from "../../ui/cx";
import { Dialog } from "../../ui/Dialog";
import { FieldMessage, Textarea } from "../../ui/Input";
import { toast } from "../../ui/Toast";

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
 * One field's writes, one at a time. Every save of the field (leaving it, a
 * close, unmount) goes through `flush`: it waits for the write before it,
 * then saves the newest pending text. `saved` is true only when that went
 * through and nothing newer waits, so an older save that lands late never
 * ends an edit that went on meanwhile.
 */
export function draftWrites(
  save: (text: string) => Promise<unknown>,
  pending: () => string | null,
) {
  let tail: Promise<unknown> = Promise.resolve(null);
  let open = 0;
  return {
    busy: () => open > 0,
    async flush() {
      open++;
      const run = tail
        .then(async () => {
          const next = pending();
          if (next !== null) await save(next);
          return null;
        })
        .catch((failure: unknown) => failure ?? new Error("Save failed"));
      tail = run;
      const failure = await run;
      open--;
      return {
        failure,
        saved: failure === null && tail === run && pending() === null,
      };
    },
  };
}

/** A promise's answer, or "slow" when it has none within `ms`. */
export function settleWithin<T>(promise: Promise<T>, ms: number) {
  return Promise.race([
    promise,
    new Promise<"slow">((resolve) => setTimeout(() => resolve("slow"), ms)),
  ]);
}

/**
 * A save while offline fails at once. TanStack Query would hold it and send
 * it on reconnect: a close would wait for good, and a text the person has
 * discarded could still be saved later.
 */
export function whenOnline(online: boolean, save: () => Promise<unknown>) {
  return online
    ? save()
    : Promise.reject(
        // i18n-ignore: internal transport message, localized in errorText
        new ApiError("internal", "No connection to the server."),
      );
}

/**
 * Text edited in place. Saves on leaving the field: blur, Escape, Enter
 * (title) or Ctrl+Enter (body); a second Escape then closes the panel.
 * Typed text is never lost without a choice: a failed save says why and
 * puts the caret back, and while text is not saved the panel only closes
 * once the person chooses to discard it.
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
  /** Why a close was stopped; the dialog that offers to discard says it. */
  const [leaving, setLeaving] = useState<string | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const stayButton = useRef<HTMLButtonElement>(null);
  // Writes run after this render: they read the newest text and props here.
  const text = useRef(value);
  const props = useRef({ value, onSave });
  props.current = { value, onSave };
  const editStart = useRef(value);
  const lastSaved = useRef<string | null>(null);
  const caret = useRef<[number, number] | null>(null);
  const gone = useRef(false);
  const show = (next: string) => {
    text.current = next;
    setDraft(next);
  };
  useEffect(() => {
    if (editing) return;
    text.current = value;
    setDraft(value);
  }, [value, editing]);

  // Against the text the edit started from or last saved, not `value`: that
  // shows a save on its way before it is rolled back.
  const pending = useCallback(() => {
    const base = lastSaved.current ?? editStart.current;
    return pendingText(text.current, base, base, multiline);
  }, [multiline]);
  const [writes] = useState(() =>
    draftWrites(async (next) => {
      await whenOnline(onlineManager.isOnline(), () =>
        props.current.onSave(next),
      );
      lastSaved.current = next;
    }, pending),
  );

  /** Back into the field, the caret where it was. */
  const refocus = () => {
    const input = field.current;
    if (!input) return;
    input.focus();
    const [from, to] = caret.current ?? [
      input.value.length,
      input.value.length,
    ];
    input.setSelectionRange(from, to);
  };
  /** One answer to a failed save, on leaving the field or the panel. */
  const fail = (failure: unknown) => {
    const reason = errorText(failure, language);
    if (gone.current) return reason;
    setEditing(true);
    setError(reason);
    toast.error(t("webTasks.notSaved", { reason }));
    // Not when the person went on to another control meanwhile.
    const active = document.activeElement;
    if (!active || active === document.body) refocus();
    return reason;
  };

  /** Before the panel closes: true keeps it open, over text not saved. */
  const block = useRef(async () => false);
  block.current = async () => {
    let result: Awaited<ReturnType<typeof writes.flush>> | "slow";
    do result = await settleWithin(writes.flush(), 1500);
    while (result !== "slow" && result.failure === null && !result.saved);
    if (result !== "slow" && result.saved) return false;
    if (result !== "slow") {
      setLeaving(fail(result.failure));
      return true;
    }
    // No answer yet: offer the choice now, and close once it is saved.
    setLeaving(t("webTasks.stillSaving"));
    void writes.flush().then(({ failure, saved }) => {
      if (resolver.current.status !== "blocked") return;
      if (failure !== null) setLeaving(fail(failure));
      else if (saved) {
        setLeaving(null);
        resolver.current.proceed?.();
      }
    });
    return true;
  };
  const blocker = useBlocker({
    // Stable, or the router would register the blocker again each render.
    shouldBlockFn: useCallback(() => block.current(), []),
    withResolver: true,
    enableBeforeUnload: useCallback(
      () => writes.busy() || pending() !== null,
      [writes, pending],
    ),
  });
  const resolver = useRef(blocker);
  resolver.current = blocker;
  const stay = () => {
    setLeaving(null);
    blocker.reset?.();
    requestAnimationFrame(refocus);
  };
  const discard = () => {
    text.current = props.current.value;
    editStart.current = props.current.value;
    lastSaved.current = null;
    setDraft(props.current.value);
    setError(null);
    setEditing(false);
    setLeaving(null);
    blocker.proceed?.();
  };

  // Leaving the panel unmounts the field without a blur: what was typed is
  // saved like on blur (after a discard, nothing is pending).
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      void writes.flush();
    };
  }, [writes]);

  const leave = async (event: FocusEvent<HTMLTextAreaElement>) => {
    // The dialog took the focus: it holds the choice, nothing to save again.
    if (resolver.current.status === "blocked") return;
    const { selectionStart, selectionEnd } = event.currentTarget;
    caret.current = [selectionStart, selectionEnd];
    if (!multiline && !text.current.replace(/\s+/g, " ").trim())
      show(props.current.value);
    const { failure, saved } = await writes.flush();
    if (failure !== null) return fail(failure);
    setError(null);
    // Back in the field meanwhile: the edit goes on.
    if (saved && document.activeElement !== field.current) setEditing(false);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape") {
      // Over a save that failed, Escape goes on to the panel, which asks
      // whether to stay or discard; leaving the field would only fail again.
      if (error) return;
      // The first Escape only leaves the field; the panel stays open.
      event.stopPropagation();
    } else if (
      event.key === "Enter" &&
      (!multiline || event.metaKey || event.ctrlKey)
    )
      event.preventDefault();
    else return;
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
            editStart.current = text.current;
            lastSaved.current = null;
          }
          setEditing(true);
        }}
        onChange={(event) => {
          show(event.target.value);
          setError(null);
        }}
        onBlur={leave}
        onKeyDown={onKeyDown}
        className={cx(
          "-mx-2 w-[calc(100%+16px)] rounded-control px-2 py-1 transition-colors duration-150 hover-fine:bg-fill-1 focus:bg-fill-1",
          className,
        )}
      />
      <FieldMessage id={id}>{error}</FieldMessage>
      <Dialog
        open={blocker.status === "blocked" && leaving !== null}
        onOpenChange={(open) => {
          if (!open) stay();
        }}
        title={t("webTasks.notSavedTitle")}
        description={leaving ?? undefined}
        initialFocus={stayButton}
      >
        <div className="flex flex-wrap justify-end gap-2 px-6 pt-5 pb-6">
          <Button variant="danger" onClick={discard}>
            {t("webTasks.discardAndLeave")}
          </Button>
          <Button ref={stayButton} variant="primary" onClick={stay}>
            {t("webTasks.stayAndKeep")}
          </Button>
        </div>
      </Dialog>
    </div>
  );
}
