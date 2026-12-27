import { useBlocker } from "@tanstack/react-router";
import type { Editor } from "@tiptap/core";
import {
  type Ref,
  useContext,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { EditingPeers } from "../editing/EditingPeers";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { descriptionFormat } from "../markdown/description";
import StaticText from "../markdown/StaticText";
import { useActors } from "../shell/data";
import { DictateButton, dictateInto } from "../tasks/Dictate";
import { taskId } from "../tasks/model";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import type { PickItem } from "../wiki/editor/SlashMenu";
import { TextConflict } from "../wiki/editor/useSharedMarkdown";
import {
  applyMarkdown,
  useWikiEditor,
  WikiEditor,
} from "../wiki/editor/useWikiEditor";
import { createShortcut } from "./createShortcut";
import { DraftBar } from "./DraftBar";
import { additions } from "./recovery";
import { KeepText } from "./UnsavedText";
import { type Target, useDraft } from "./useDraft";
import "../markdown/text.css";
import "../tasks/panel/description.css";

type TextRow = { bodyMd: string; updatedAt: string };
type Labels = { label: string; placeholder: string };
export type Flush = () => Promise<boolean>;

function usePanelEditor(
  markdown: string,
  { label, placeholder }: Labels,
  onChange: (editor: Editor) => void,
  onUploads?: (count: number) => void,
) {
  const t = useT();
  const { list } = useActors();
  const people = useMemo(
    () => new Map(list.map((a) => [a.handle.toLowerCase(), a.name])),
    [list],
  );
  const [uploads, setUploads] = useState(0);
  const { editor, callbacks } = useWikiEditor({
    markdown,
    panel: {
      label,
      placeholder,
      parse: descriptionFormat.parse,
    },
    people: () => people,
    onChange,
    onUploads: (delta) => {
      setUploads((n) => n + delta);
      onUploads?.(delta);
    },
    onLeaveTop: () => editor?.commands.blur(),
    async lookup(query) {
      const q = query.trim().toLowerCase();
      const items: PickItem[] = list
        .filter((a) => a.handle.toLowerCase().startsWith(q))
        .slice(0, 5)
        .map((a) => ({
          id: a.id,
          group: t("webWiki.peopleGroup"),
          title: a.name,
          glyph: "@",
          hint: `@${a.handle}`,
          run: (e, range) =>
            e
              .chain()
              .focus()
              .deleteRange(range)
              .insertContent(`@${a.handle} `)
              .run(),
        }));
      if (!q) return items;
      const hits = await op("search", { query: q, limit: 5 }).catch(() => null);
      const link = (group: string, title: string, href: string): PickItem => ({
        id: href,
        group,
        title,
        glyph: "↗",
        run: (e, range) =>
          e
            .chain()
            .focus()
            .deleteRange(range)
            .insertContent([
              {
                type: "text",
                text: title,
                marks: [{ type: "link", attrs: { href } }],
              },
              { type: "text", text: " " },
            ])
            .run(),
      });
      return [
        ...items,
        ...(hits?.docs ?? []).map((d) =>
          link(t("webWiki.pageGroup"), d.title, `/wiki/${d.slug}`),
        ),
        ...(hits?.tasks ?? []).map((d) =>
          link(
            t("webWiki.tasksGroup"),
            `${taskId(d)} ${d.title}`,
            `/tasks/${taskId(d)}`,
          ),
        ),
        ...(hits?.projects ?? []).map((d) =>
          link(t("nav.projects"), d.name, `/projekte/${d.slug}`),
        ),
      ];
    },
  });

  return { editor, callbacks, uploads };
}

export function NewText({
  value,
  onChange,
  onUploads,
  onCreate,
  ...labels
}: Labels & {
  value: string;
  onChange: (text: string) => void;
  onUploads?: (delta: number) => void;
  onCreate?: () => void;
}) {
  const [initial] = useState(value);
  const source = useRef(initial);
  const last = useRef(initial);
  const { editor, callbacks } = usePanelEditor(
    initial,
    labels,
    (current) => {
      last.current = descriptionFormat.write(source.current, current.state.doc);
      onChange(last.current);
    },
    onUploads,
  );
  // The task composer can reset after Send, restore a failed send or
  // move pasted lines from the title into an already open description.
  useEffect(() => {
    if (!editor || last.current === value) return;
    applyMarkdown(editor, value, false, undefined, descriptionFormat.parse);
    source.current = last.current = value;
  }, [editor, value]);
  const field = (
    <section
      className="task-description relative min-w-0 py-1 text-body text-text-2 focus-within:text-text"
      aria-label={labels.label}
    >
      {editor && <WikiEditor editor={editor} callbacks={callbacks} />}
    </section>
  );
  if (!onCreate) return field;
  return (
    <>
      <div
        className="min-w-0 flex-1 max-h-56 overflow-y-auto px-2"
        onKeyDownCapture={(event) => {
          if (!createShortcut(event.nativeEvent)) return;
          event.preventDefault();
          event.stopPropagation();
          onCreate();
        }}
      >
        {field}
      </div>
      {editor && (
        <DictateButton
          className="-mt-1 -mr-1.5"
          onText={(text) => dictateInto(editor, text)}
        />
      )}
    </>
  );
}

export default function DraftEditor({
  target,
  value,
  ref,
  writeFields,
  ...labels
}: Labels & {
  target: { kind: Exclude<Target["kind"], "page" | "rules">; id: string };
  value: TextRow;
  ref?: Ref<Flush>;
  writeFields?: Parameters<typeof useDraft<TextRow>>[0]["writeFields"];
}) {
  const t = useT();
  const keep = useContext(KeepText);
  const [initial] = useState(value);
  const { editor, callbacks, uploads } = usePanelEditor(
    initial.bodyMd,
    labels,
    (current) => schedule(current),
  );
  const {
    draft,
    anchors,
    refresh,
    base,
    reset,
    schedule,
    settle,
    save,
    status,
    failure,
    conflict,
    choose,
  } = useDraft({
    target,
    editor,
    initial,
    value,
    format: descriptionFormat,
    onUnsavedClose: (before, after) => keep(additions(before, after)),
    paused: () => !!uploads,
    writeFields,
  });

  // A status change can arrive before the debounce timer or an in-flight
  // write. The server must see the last keystroke before it closes the task.
  const flush = async () => !uploads && (await settle());
  useImperativeHandle(ref, () => flush);
  const blocker = useBlocker({
    shouldBlockFn: async () => !(await flush()),
    enableBeforeUnload: false,
    withResolver: true,
  });
  const stay = useRef<HTMLButtonElement>(null);
  return (
    <section
      className="task-description relative min-w-0 py-1 text-body text-text-2 focus-within:text-text"
      aria-label={labels.label}
    >
      {!editor && (
        <StaticText
          source={value.bodyMd || labels.placeholder}
          compact={false}
          flattenTables={false}
        />
      )}
      {editor && (
        <div
          className="task-editor"
          data-note={target.kind !== "task" || undefined}
        >
          <EditingPeers
            editor={editor}
            kind={target.kind}
            id={target.id}
            base={anchors}
            onDraft={refresh}
          />
          <WikiEditor editor={editor} callbacks={callbacks} />
        </div>
      )}
      {uploads > 0 && (
        <span role="status" className="text-meta">
          {t("webWiki.laedtHoch")}
        </span>
      )}
      {status === "error" && (
        <div
          role="alert"
          className="flex flex-wrap items-center gap-2 text-meta"
        >
          <Button size="sm" onClick={() => void save()}>
            {t("webWiki.nichtGespeichert")} · {t("webWiki.nochmal")}
          </Button>
          {failure.current != null && <span>{errorText(failure.current)}</span>}
        </div>
      )}
      {conflict && (
        <TextConflict choose={choose}>
          {t(
            target.kind === "task"
              ? "webTasks.descriptionConflict"
              : "publish.noteConflict",
          )}
        </TextConflict>
      )}
      <DraftBar state={draft} disabled={!!uploads || !!conflict} />
      <Dialog
        open={blocker.status === "blocked"}
        onOpenChange={(open) => !open && blocker.reset?.()}
        title={t("webTasks.notSavedTitle")}
        initialFocus={stay}
      >
        <div className="flex flex-wrap justify-end gap-2 px-6 pt-5 pb-6">
          <Button
            variant="danger"
            onClick={() => {
              reset(base.current);
              blocker.proceed?.();
            }}
          >
            {t("webTasks.discardAndLeave")}
          </Button>
          <Button ref={stay} variant="primary" onClick={blocker.reset}>
            {t("webTasks.stayAndKeep")}
          </Button>
        </div>
      </Dialog>
    </section>
  );
}
