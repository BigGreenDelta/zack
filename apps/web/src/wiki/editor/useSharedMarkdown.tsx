import type { Editor } from "@tiptap/core";
import { mergeMarkdown } from "@zack/core/merge-markdown";
import {
  type ReactNode,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import type { LocalCopy, WordKey, WordStore } from "../../drafts/localWords";
import { useT } from "../../i18n";
import { autosave } from "../../lib/autosave";
import { Button } from "../../ui/Button";
import { parseMarkdown, serializeMarkdown, writeBack } from "./extensions";
import { applyMarkdown } from "./useWikiEditor";

export type SaveStatus =
  | "idle"
  | "dirty"
  | "saving"
  | "saved"
  | "error"
  | "conflict";

const largePage = (doc: Editor["state"]["doc"] | null) =>
  !!doc && doc.content.size > 16_000;

export type Options<Row> = {
  editor: Editor | null;
  format?: {
    parse: typeof parseMarkdown;
    write: (source: string, doc: Editor["state"]["doc"]) => string;
  };
  initial: Row;
  value: Row;
  text: (row: Row) => string;
  /** An opaque concurrency token, e.g. the last time this draft changed. */
  version: (row: Row) => string;
  older?: (next: Row, base: Row) => boolean;
  /** No text means only another field may need saving. Return null for no change. */
  write: (
    base: Row,
    text?: string,
  ) => Promise<{ saved: Row } | { stale: Row } | "retry" | null>;
  manual?: boolean;
  local?: {
    store: WordStore;
    key: WordKey;
    ready: boolean;
    error: unknown;
  };
  paused?: () => boolean;
  onUnsavedClose?: (before: string, after: string) => void;
  onApplied?: (editor: Editor) => void;
  /** Optional fields saved atomically with this editor, e.g. a title. */
  dirty?: () => boolean;
  clashes?: (base: Row, next: Row) => boolean;
  recover?: (
    base: Row,
    source: string,
    next: Row,
  ) => ((mine: string) => string | null) | null;
  accept?: (next: Row, keepMine: boolean) => void;
};

/** The server row and the editor's normalized text are separate baselines.
 * A guarded write that loses a race brings back the new row for the same
 * merge as a live update, with anything typed during the request included. */
export function useSharedMarkdown<Row>(options: Options<Row>) {
  const { editor, initial, value } = options;
  const current = useRef(options);
  current.current = options;
  const base = useRef(initial);
  // A successful write advances the guard, but the editor still contains
  // the blocks built from the last text actually applied to it.
  const origin = useRef(options.text(initial));
  const latestDoc = useRef<Editor["state"]["doc"] | null>(null);
  const saved = useRef<string | null>(null);
  // Unchanged ProseMirror nodes retain their identity across edits. Track
  // which blanks came from Markdown, including ones restored by Undo.
  const blanks = useRef(new WeakSet<Editor["state"]["doc"]>());
  const rememberBlanks = useCallback((editor: Editor, source: string) => {
    if (!source.includes("&nbsp;") && !source.includes("\n\n\n\n")) return;
    const content = parseMarkdown(source).content;
    editor.state.doc.forEach((node, _, i) => {
      if (
        content?.[i]?.type === "paragraph" &&
        !content[i].content?.length &&
        node.type.name === "paragraph" &&
        !node.content.size
      )
        blanks.current.add(node);
    });
  }, []);
  // An unfinished marker or trailing space still depends on surrounding
  // Markdown after a save. Protect it until the next key or cursor move.
  const opened = useRef<Editor["state"]["doc"] | null>(null);
  // Avatars use base to identify what is actually on screen. While the
  // selection prevents display, guard writes with the newer row and merge
  // from the raw source corresponding to saved on this screen.
  const waiting = useRef<{ row: Row; source: string } | null>(null);
  const recovery = useRef<((mine: string) => string | null) | null>(null);
  // A merged draft can contain explicit blank lines that disappear on
  // serialization. Keep their source for writeBack until the draft saves.
  const draft = useRef<{ source: string; normalized: string } | null>(null);
  const [timer] = useState(autosave);
  const [status, setStatus] = useState<SaveStatus>("idle");
  const [conflict, setConflict] = useState<Row | null>(null);
  const blocked = useRef(false);
  const failure = useRef<unknown>(null);
  const inFlight = useRef<Promise<void> | null>(null);
  const again = useRef(false);
  const copy = useRef<LocalCopy | undefined>(undefined);
  const [restored, setRestored] = useState(false);

  const currentMarkdown = useCallback(() => {
    const { format } = current.current;
    if (format && latestDoc.current)
      return format.write(origin.current, latestDoc.current);
    const doc = latestDoc.current;
    return doc
      ? serializeMarkdown(doc.toJSON(), {
          stored: (i) => blanks.current.has(doc.child(i)),
        })
      : null;
  }, []);
  const pending = useCallback(
    (markdown = currentMarkdown()) => {
      if (markdown === null || markdown === saved.current) return undefined;
      const original =
        draft.current?.source ??
        waiting.current?.source ??
        current.current.text(base.current);
      const normalized = draft.current?.normalized ?? saved.current;
      return current.current.format ||
        original === normalized ||
        !latestDoc.current
        ? markdown
        : writeBack(original, latestDoc.current.toJSON(), normalized, markdown);
    },
    [currentMarkdown],
  );
  const ask = useCallback(
    (next: Row) => {
      timer.cancel();
      blocked.current = true;
      setConflict(next);
      setStatus("conflict");
    },
    [timer],
  );

  const reconcile = useCallback(
    (next: Row, keepMine: boolean, merged?: string, restoring = false) => {
      const { editor, text, onApplied, accept } = current.current;
      const previous = waiting.current?.source ?? text(base.current);
      // The last guarded save can race another writer after unmount.
      // Keep merging against the captured document without touching the view.
      if (!editor || editor.isDestroyed) {
        waiting.current = { row: next, source: previous };
        return;
      }
      const local =
        restoring || (keepMine && currentMarkdown() !== saved.current);
      const apply = !local || merged !== undefined;
      accept?.(next, keepMine);
      if (apply) {
        const line = editor.state.selection.$head.parent;
        const open = line === opened.current;
        const show = (original?: string) =>
          applyMarkdown(
            editor,
            merged ?? text(next),
            keepMine && !restoring,
            original,
            current.current.format?.parse,
          );
        // Preserve the space across edits elsewhere. If this line changed,
        // a reader can follow its replacement once the space is saved.
        const deferred = show(open ? undefined : previous) === null;
        if (
          deferred &&
          (!open || local || !line.content.size || show(previous) === null)
        ) {
          waiting.current = { row: next, source: previous };
          return;
        }
        origin.current = merged ?? text(next);
        latestDoc.current = editor.state.doc;
        rememberBlanks(editor, merged ?? text(next));
        draft.current =
          local && merged !== undefined
            ? {
                source: merged,
                normalized: currentMarkdown() ?? merged,
              }
            : null;
        opened.current =
          open && keepMine && !deferred
            ? editor.state.selection.$head.parent
            : null;
        onApplied?.(editor);
      }
      waiting.current = null;
      recovery.current = null;
      base.current = next;
      saved.current = local
        ? current.current.format
          ? text(next)
          : serializeMarkdown(parseMarkdown(text(next)))
        : currentMarkdown();
      if (!restoring && copy.current && !copy.current.flush())
        setRestored(false);
    },
    [currentMarkdown, rememberBlanks],
  );

  // A discard can change the very line being typed. Until it is safe to
  // redraw, strip the discarded portion from both sides of each local edit,
  // including keys typed while the previous save was in flight.
  const merge = useCallback((source: string, mine: string, next: Row) => {
    const { text, recover } = current.current;
    const project = recovery.current;
    if (project) {
      const before = project(source);
      const after = project(mine);
      return before === null || after === null
        ? null
        : mergeMarkdown(before, after, text(next));
    }
    const merged = mergeMarkdown(source, mine, text(next));
    if (merged !== null || !recover) return merged;
    // The discard can already be waiting when the next key arrives.
    const carry =
      recover(base.current, source, next) ??
      (waiting.current && recover(waiting.current.row, source, next));
    if (!carry) return null;
    const recovered = carry(mine);
    if (recovered !== null) recovery.current = carry;
    return recovered;
  }, []);

  const receive = useCallback(
    (next: Row) => {
      const { text, manual, clashes } = current.current;
      const old = waiting.current?.row ?? base.current;
      if (blocked.current || clashes?.(old, next)) return ask(next);
      const original = waiting.current?.source ?? text(old);
      const mine = original !== text(next) ? pending() : undefined;
      if (mine === undefined) return reconcile(next, true);
      const merged = manual ? null : merge(original, mine, next);
      if (merged === null) return ask(next);
      reconcile(next, true, merged);
    },
    [ask, pending, reconcile, merge],
  );

  useEffect(() => {
    if (!editor) return;
    latestDoc.current = editor.state.doc;
    rememberBlanks(editor, current.current.text(base.current));
    saved.current ??= currentMarkdown();
    // Selection updates precede onUpdate. Let the local transaction finish
    // before reading the edited document or dispatching a remote one.
    const retry = () => {
      if (opened.current !== editor.state.selection.$head.parent)
        opened.current = null;
      if (waiting.current === null) return;
      queueMicrotask(() => {
        if (
          waiting.current !== null &&
          !blocked.current &&
          !inFlight.current &&
          !editor.isDestroyed
        )
          receive(waiting.current.row);
      });
    };
    editor.on("selectionUpdate", retry).on("update", retry).on("blur", retry);
    return () => {
      editor
        .off("selectionUpdate", retry)
        .off("update", retry)
        .off("blur", retry);
    };
  }, [editor, currentMarkdown, receive, rememberBlanks]);
  useEffect(() => {
    if (!editor) return;
    const apply = () => {
      const { version, older, text } = current.current;
      const latest = waiting.current?.row ?? base.current;
      if (
        (version(value) === version(latest) && text(value) === text(latest)) ||
        older?.(value, latest)
      )
        return;
      receive(value);
    };
    // A newer live update can arrive before our own response. Compare it
    // with the acknowledged baseline once the write has settled.
    if (!inFlight.current) return apply();
    let obsolete = false;
    void inFlight.current.then(() => {
      if (!obsolete) apply();
    });
    return () => {
      obsolete = true;
    };
  }, [editor, value, receive]);

  const { store, key, ready, error } = options.local ?? {};
  useEffect(() => {
    if (!editor || !key || !store) {
      copy.current = undefined;
      return;
    }
    const local = store(key, () => {
      const mine = pending();
      if (mine === undefined) return;
      return {
        base: waiting.current?.source ?? current.current.text(base.current),
        mine,
      };
    });
    copy.current = local;
    return () => local.close();
  }, [editor, store, key, pending]);
  useEffect(() => {
    if (!key || !store) return;
    if (error) copy.current?.failed(error);
    if (!ready || !editor) return;
    // Wait for draft.get, including on a warm cache. Leave the recovered
    // change local until the next edit or save so Discard remains useful.
    copy.current?.restore(({ base: before, mine }, retrying) => {
      const next = retrying ? base.current : current.current.value;
      const theirs = current.current.text(next);
      const merged = mergeMarkdown(before, mine, theirs);
      if (merged === theirs) return;
      reconcile(next, true, merged ?? mine, true);
      setRestored(true);
      if (merged === null) {
        waiting.current = { row: next, source: before };
        saved.current = current.current.format
          ? before
          : serializeMarkdown(parseMarkdown(before));
        ask(next);
      }
    });
  }, [editor, store, key, ready, error, ask, reconcile]);

  const save = useCallback((): Promise<void> => {
    timer.cancel();
    if (blocked.current || current.current.manual || current.current.paused?.())
      return Promise.resolve();
    if (inFlight.current) {
      again.current = true;
      return inFlight.current;
    }
    const run = async () => {
      let retries = 0;
      let delay = 0;
      do {
        again.current = false;
        timer.cancel();
        const { write, text, manual, paused } = current.current;
        if (blocked.current || manual || paused?.()) return;
        const doc = latestDoc.current;
        const markdown = currentMarkdown() ?? saved.current;
        if (markdown === null) return;
        const mine = pending(markdown);
        const old = waiting.current?.row ?? base.current;
        if (copy.current && mine !== undefined && largePage(doc))
          copy.current.flush({
            base: waiting.current?.source ?? text(old),
            mine,
          });
        const body =
          waiting.current === null || mine === undefined
            ? mine
            : merge(waiting.current.source, mine, old);
        if (body === null) return ask(old);
        setStatus("saving");
        const result = await write(old, body).catch((error) => {
          copy.current?.failed(error, mine);
          if (!again.current) throw error;
          return "retry" as const;
        });
        // Access may have changed while the request was in flight.
        if (current.current.manual) return;
        if (result === "retry" || (result && "stale" in result)) {
          if (result !== "retry") receive(result.stale);
          if (blocked.current) return;
          // A save queued during this request gets its own attempts,
          // including a final flush while leaving the page.
          if (again.current) retries = 0;
          else if (++retries > 4) return setStatus("error");
          // A merged edit already has a new baseline. Retry it before
          // the other writer's next autosave, backing off on other races.
          if (result === "retry" || text(old) === text(result.stale)) {
            delay += 100;
            await new Promise((resolve) => setTimeout(resolve, delay));
          }
          again.current = true;
        } else {
          retries = 0;
          delay = 0;
          if (result) {
            // An identical edit to another field may succeed as a no-op
            // even though text changed since the editor read it.
            if (mine !== undefined) {
              draft.current = null;
              saved.current = markdown;
              if (waiting.current !== null || body !== text(result.saved)) {
                waiting.current = { row: result.saved, source: mine };
                receive(result.saved);
              } else base.current = result.saved;
            } else if (waiting.current || text(old) !== text(result.saved))
              receive(result.saved);
            else base.current = result.saved;
          }
          // Newer keys already scheduled their own snapshot. Avoid another
          // expensive writeBack in the middle of typing on a large page.
          if (
            copy.current &&
            (doc === latestDoc.current || !largePage(latestDoc.current)) &&
            !copy.current.flush()
          )
            setRestored(false);
          if (!blocked.current) setStatus("saved");
        }
      } while (again.current);
    };
    failure.current = null;
    inFlight.current = run()
      .catch((error) => {
        failure.current = error;
        setStatus("error");
      })
      .finally(() => {
        inFlight.current = null;
        if (waiting.current !== null && !blocked.current)
          receive(waiting.current.row);
      });
    return inFlight.current;
  }, [timer, currentMarkdown, pending, receive, ask, merge]);

  const schedule = useCallback(
    (source?: Editor) => {
      if (source) {
        const line = source.state.selection.$head.parent;
        opened.current =
          !line.content.size ||
          line.lastChild?.type.name === "hardBreak" ||
          line.lastChild?.text?.endsWith(" ")
            ? line
            : null;
        latestDoc.current = source.state.doc;
        copy.current?.schedule(largePage(latestDoc.current));
        setRestored(false);
      }
      if (blocked.current) return;
      setStatus("dirty");
      if (!current.current.manual) timer.schedule(save);
    },
    [timer, save],
  );
  const dirty = useCallback(
    () => currentMarkdown() !== saved.current || !!current.current.dirty?.(),
    [currentMarkdown],
  );
  const settle = useCallback(async () => {
    await save();
    return !blocked.current && !dirty();
  }, [save, dirty]);

  useEffect(() => {
    const flush = () => {
      if (document.visibilityState === "hidden" && dirty()) void save();
    };
    const warn = (event: BeforeUnloadEvent) => {
      if (!dirty()) return;
      void save();
      event.preventDefault();
    };
    document.addEventListener("visibilitychange", flush);
    window.addEventListener("beforeunload", warn);
    return () => {
      document.removeEventListener("visibilitychange", flush);
      window.removeEventListener("beforeunload", warn);
      // Access can disappear while a save is in flight. The captured
      // document survives unmount. Wait for the last queued write before
      // offering any remaining local changes to the person who typed them.
      const { onUnsavedClose } = current.current;
      void save().then(() => {
        if (!onUnsavedClose || copy.current?.flush()) return;
        const after = pending();
        if (after !== undefined) onUnsavedClose(saved.current ?? "", after);
      });
    };
  }, [save, dirty, pending]);

  const choose = (keep: boolean) => {
    if (!conflict) return;
    const mine = keep ? pending() : undefined;
    const { text } = current.current;
    const merged =
      mine === undefined
        ? null
        : mergeMarkdown(
            waiting.current?.source ?? text(base.current),
            mine,
            text(conflict),
            true,
          );
    reconcile(
      conflict,
      keep,
      merged === mine ? undefined : (merged ?? undefined),
    );
    blocked.current = false;
    setConflict(null);
    setStatus(keep ? "dirty" : "idle");
    if (keep) void save();
  };
  const reset = (next: Row) => {
    timer.cancel();
    blocked.current = false;
    setConflict(null);
    reconcile(next, false);
    setStatus("idle");
  };
  return {
    base,
    discardRestored: restored
      ? () => reset(conflict ?? waiting.current?.row ?? base.current)
      : undefined,
    reset,
    latestDoc,
    currentMarkdown,
    failure,
    pending,
    schedule,
    save,
    settle,
    status,
    setStatus,
    conflict,
    blocked,
    reconcile,
    ask,
    choose,
  };
}

export function TextConflict({
  children,
  choose,
}: {
  children: ReactNode;
  choose: (keep: boolean) => void;
}) {
  const t = useT();
  return (
    <div
      role="alert"
      className="mb-4 flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[16px] bg-bernstein/10 px-4 py-3 text-meta shadow-[inset_0_0_0_1px_rgb(from_var(--color-bernstein)_r_g_b/0.38)]"
    >
      <span className="min-w-0 flex-1 text-text">{children}</span>
      <span className="flex gap-1.5">
        <Button size="sm" onClick={() => choose(false)}>
          {t("webWiki.neueFassungLaden")}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => choose(true)}>
          {t("webWiki.meineBehalten")}
        </Button>
      </span>
    </div>
  );
}
