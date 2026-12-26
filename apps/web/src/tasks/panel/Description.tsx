import { useBlocker } from "@tanstack/react-router";
import {
  type Ref,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { DraftBar } from "../../drafts/DraftBar";
import { useDraft } from "../../drafts/useDraft";
import { EditingPeers } from "../../editing/EditingPeers";
import { useT } from "../../i18n";
import { ApiError, op } from "../../lib/api";
import { descriptionFormat } from "../../markdown/description";
import StaticText from "../../markdown/StaticText";
import { useActors } from "../../shell/data";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";
import { publishChecks } from "../../wiki/checks";
import type { PickItem } from "../../wiki/editor/SlashMenu";
import { TextConflict } from "../../wiki/editor/useSharedMarkdown";
import { useWikiEditor, WikiEditor } from "../../wiki/editor/useWikiEditor";
import type { TaskDetail } from "../model";
import "../../markdown/text.css";
import "./description.css";

const row = (task: Pick<TaskDetail, "updatedAt" | "body">) => ({
  bodyMd: task.body ?? "",
  updatedAt: task.updatedAt,
});

export default function Description({
  task,
  ref,
}: {
  task: TaskDetail;
  ref: Ref<() => Promise<boolean>>;
}) {
  const t = useT();
  const { list } = useActors();
  const people = useMemo(
    () => new Map(list.map((a) => [a.handle.toLowerCase(), a.name])),
    [list],
  );
  const value = useMemo(() => row(task), [task]);
  const [initial] = useState(value);
  const [uploads, setUploads] = useState(0);
  const { editor, callbacks } = useWikiEditor({
    markdown: initial.bodyMd,
    panel: {
      label: t("webTasks.descriptionLabel"),
      placeholder: t("webTasks.descriptionPlaceholder"),
      parse: descriptionFormat.parse,
    },
    people: () => people,
    onChange: (current) => schedule(current),
    onUploads: (delta) => setUploads((n) => n + delta),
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
            `Z-${d.num} ${d.title}`,
            `/?t=${d.num}`,
          ),
        ),
        ...(hits?.projects ?? []).map((d) =>
          link(t("nav.projects"), d.name, `/projekte/${d.slug}`),
        ),
      ];
    },
  });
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
    conflict,
    choose,
  } = useDraft({
    target: { kind: "task", id: task.id },
    editor,
    initial,
    value,
    format: descriptionFormat,
    paused: () => !!uploads,
    async writeFields(old, body, baseline) {
      if (body === undefined) return null;
      const tick = publishChecks(old.bodyMd, baseline, body);
      if (tick === undefined) return null;
      try {
        const saved = await op("task.update", {
          id: task.num,
          body: tick,
          expectedBody: old.bodyMd,
        });
        return { saved: row(saved) };
      } catch (error) {
        if (!(error instanceof ApiError && error.code === "conflict"))
          throw error;
        return { stale: row(await op("task.get", { id: task.num })) };
      }
    },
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
      aria-label={t("webTasks.descriptionLabel")}
    >
      {!editor && (
        <StaticText
          source={value.bodyMd || t("webTasks.descriptionPlaceholder")}
          compact={false}
          flattenTables={false}
        />
      )}
      {editor && (
        <div className="task-editor">
          <EditingPeers
            editor={editor}
            kind="task"
            id={task.id}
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
        <Button size="sm" onClick={() => void save()}>
          {t("webWiki.nichtGespeichert")} · {t("webWiki.nochmal")}
        </Button>
      )}
      {conflict && (
        <TextConflict choose={choose}>
          {t("webTasks.descriptionConflict")}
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
