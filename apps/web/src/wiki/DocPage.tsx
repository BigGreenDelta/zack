import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import type { Editor } from "@tiptap/core";
import { EditorContent } from "@tiptap/react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useShortcut } from "../keyboard/registry";
import { ApiError, op, opKey } from "../lib/api";
import { useActors, useProjects } from "../shell/data";
import { ActorName } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Textarea } from "../ui/Input";
import {
  IconFolder,
  IconHistory,
  IconMore,
  IconPlus,
  IconTrash,
} from "../ui/icons";
import { Menu } from "../ui/Menu";
import { docQuery, takeDocFocus, useWikiActions } from "./actions";
import { DocMemoryBottom, DocMemoryTop } from "./DocMemory";
import { useSections } from "./DocTree";
import { serializeMarkdown } from "./editor/extensions";
import { StaticDoc, useWikiEditor } from "./editor/useWikiEditor";
import { History, useRestoreVersion, type VersionPreview } from "./History";
import { ancestors, type DocDetail, editedAt, findNode } from "./model";

type Status = "idle" | "dirty" | "saving" | "saved" | "error" | "conflict";

const SAVE_DELAY = 700;

function SaveStatus({
  status,
  uploads,
  onRetry,
}: {
  status: Status;
  uploads: number;
  onRetry: () => void;
}) {
  const [fresh, setFresh] = useState(false);
  useEffect(() => {
    if (status !== "saved") return;
    setFresh(true);
    const timer = setTimeout(() => setFresh(false), 1800);
    return () => clearTimeout(timer);
  }, [status]);
  if (uploads > 0)
    return <span className="text-meta text-text-3">Lädt hoch …</span>;
  if (status === "error")
    return (
      <span className="flex items-center gap-2 text-meta text-danger">
        Nicht gespeichert
        <button
          type="button"
          onClick={onRetry}
          className="press rounded-[6px] px-1.5 text-text underline-offset-2 outline-none hover-fine:underline focus-visible:outline-solid"
        >
          Nochmal
        </button>
      </span>
    );
  const label =
    status === "saving" || status === "dirty" ? "Speichert …" : "Gespeichert";
  const visible = status === "saving" || status === "dirty" || fresh;
  return (
    <span
      aria-live="polite"
      className={cx(
        "text-meta text-text-2 transition-opacity duration-300",
        visible ? "opacity-100" : "opacity-0",
      )}
    >
      {label}
    </span>
  );
}

/**
 * One document: breadcrumb, title and editor in a calm reading column.
 * Autosaves after a short pause; never overwrites a newer server version
 * silently, it asks in one line instead.
 */
export function DocPage({
  slug,
  treeButton,
}: {
  slug: string;
  /** Opens the document tree on narrow screens. */
  treeButton?: React.ReactNode;
}) {
  const { data: doc } = useQuery(docQuery(slug));
  if (!doc) return null;
  return <DocView key={doc.id} initial={doc} treeButton={treeButton} />;
}

function DocView({
  initial,
  treeButton,
}: {
  initial: DocDetail;
  treeButton?: React.ReactNode;
}) {
  const client = useQueryClient();
  const slug = initial.slug;
  const { data: doc = initial } = useQuery(docQuery(slug));
  const { byId, byHandle } = useActors();
  const { list: projects } = useProjects();
  const { docs, sections } = useSections();
  const actions = useWikiActions();

  const [title, setTitle] = useState(initial.title);
  const [status, setStatus] = useState<Status>("idle");
  const [uploads, setUploads] = useState(0);
  const [conflict, setConflict] = useState<DocDetail | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [preview, setPreview] = useState<VersionPreview | null>(null);
  const titleRef = useRef<HTMLTextAreaElement>(null);

  /** The server version the editor content is based on. */
  const base = useRef(initial);
  const savedMarkdown = useRef<string | null>(null);
  const savedTitle = useRef(initial.title);
  const latestTitle = useRef(initial.title);
  const latestDoc = useRef<Editor["state"]["doc"] | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const inFlight = useRef<Promise<void> | null>(null);
  const again = useRef(false);
  const blocked = useRef(false);

  const currentMarkdown = useCallback(() => {
    const json = latestDoc.current?.toJSON();
    return json ? serializeMarkdown(json) : null;
  }, []);

  const save = useCallback((): Promise<void> => {
    clearTimeout(timer.current);
    if (blocked.current) return Promise.resolve();
    if (inFlight.current) {
      again.current = true;
      return inFlight.current;
    }
    const markdown = currentMarkdown() ?? savedMarkdown.current;
    const typedTitle = latestTitle.current;
    const nextTitle = typedTitle.trim() || savedTitle.current;
    if (markdown === null) return Promise.resolve();
    if (
      markdown === savedMarkdown.current &&
      nextTitle === savedTitle.current
    ) {
      setStatus((s) => (s === "dirty" || s === "saving" ? "saved" : s));
      return Promise.resolve();
    }
    setStatus("saving");
    const run = (async () => {
      try {
        const saved = await op("doc.update", {
          slug,
          bodyMd: markdown,
          expectedUpdatedAt: base.current.updatedAt,
          ...(nextTitle !== savedTitle.current ? { title: nextTitle } : {}),
        });
        const renamed = saved.title !== savedTitle.current;
        // Someone else renamed the document and the title here was left
        // alone meanwhile: take theirs, or the next save would undo it.
        if (saved.title !== nextTitle && latestTitle.current === typedTitle) {
          latestTitle.current = saved.title;
          setTitle(saved.title);
        }
        const merged: DocDetail = {
          ...base.current,
          ...saved,
        };
        base.current = merged;
        savedMarkdown.current = markdown;
        savedTitle.current = saved.title;
        blocked.current = false;
        client.setQueryData<DocDetail>(docQuery(slug).queryKey, (prev) =>
          prev ? { ...prev, ...saved } : merged,
        );
        if (renamed)
          void client.invalidateQueries({ queryKey: opKey("doc.list") });
        void client.invalidateQueries({ queryKey: docQuery(slug).queryKey });
        void client.invalidateQueries({
          queryKey: opKey("doc.history", { slug, limit: 50 }),
        });
        setStatus("saved");
      } catch (error) {
        if (error instanceof ApiError && error.code === "conflict") {
          const fresh = await op("doc.get", { slug }).catch(() => null);
          if (fresh) {
            blocked.current = true;
            setConflict(fresh);
            setStatus("conflict");
            return;
          }
        }
        setStatus("error");
      } finally {
        inFlight.current = null;
        if (again.current) {
          again.current = false;
          void save();
        }
      }
    })();
    inFlight.current = run;
    return run;
  }, [client, slug, currentMarkdown]);

  const schedule = useCallback(() => {
    if (blocked.current) return;
    setStatus((s) => (s === "conflict" ? s : "dirty"));
    clearTimeout(timer.current);
    timer.current = setTimeout(() => void save(), SAVE_DELAY);
  }, [save]);

  const editor = useWikiEditor({
    markdown: initial.bodyMd,
    onChange: (current) => {
      latestDoc.current = current.state.doc;
      schedule();
    },
    onUploads: (delta) => setUploads((n) => n + delta),
    onLeaveTop: () => {
      const field = titleRef.current;
      field?.focus();
      field?.setSelectionRange(field.value.length, field.value.length);
    },
  });

  // The normalised Markdown of what the editor shows is the saved baseline,
  // so opening a document never writes it back.
  useEffect(() => {
    if (!editor) return;
    latestDoc.current = editor.state.doc;
    savedMarkdown.current ??= currentMarkdown();
  }, [editor, currentMarkdown]);

  // Just created here: keep typing in the new document.
  useEffect(() => {
    if (!editor) return;
    const target = takeDocFocus(slug);
    if (target === "body") editor.commands.focus("start");
    if (target === "title") {
      titleRef.current?.focus();
      titleRef.current?.select();
    }
  }, [editor, slug]);

  const applyServer = useCallback(
    (next: DocDetail) => {
      if (!editor) return;
      const { from, to } = editor.state.selection;
      editor.commands.setContent(next.bodyMd, {
        contentType: "markdown",
        emitUpdate: false,
      });
      const max = editor.state.doc.content.size;
      editor.commands.setTextSelection({
        from: Math.min(from, max),
        to: Math.min(to, max),
      });
      latestDoc.current = editor.state.doc;
      base.current = next;
      savedMarkdown.current = currentMarkdown();
      savedTitle.current = next.title;
      latestTitle.current = next.title;
      setTitle(next.title);
    },
    [editor, currentMarkdown],
  );

  // Someone else saved: follow along when nothing is pending, ask otherwise.
  useEffect(() => {
    if (!editor || doc.updatedAt === base.current.updatedAt) return;
    const sameContent =
      doc.bodyMd === base.current.bodyMd && doc.title === base.current.title;
    if (sameContent) {
      base.current = doc;
      return;
    }
    if (inFlight.current) return;
    const pending =
      currentMarkdown() !== savedMarkdown.current ||
      latestTitle.current.trim() !== savedTitle.current;
    if (pending) {
      blocked.current = true;
      clearTimeout(timer.current);
      setConflict(doc);
      setStatus("conflict");
    } else applyServer(doc);
  }, [doc, editor, applyServer, currentMarkdown]);

  // Pending changes are saved when leaving the document or the tab.
  useEffect(() => {
    const flush = () => {
      if (document.visibilityState === "hidden") void save();
    };
    const warn = (event: BeforeUnloadEvent) => {
      const pending =
        currentMarkdown() !== savedMarkdown.current ||
        latestTitle.current.trim() !== savedTitle.current;
      if (!pending || blocked.current) return;
      void save();
      event.preventDefault();
    };
    document.addEventListener("visibilitychange", flush);
    window.addEventListener("beforeunload", warn);
    return () => {
      document.removeEventListener("visibilitychange", flush);
      window.removeEventListener("beforeunload", warn);
      void save();
    };
  }, [save, currentMarkdown]);

  useShortcut("wiki.save", () => void save());
  const versions = useRestoreVersion({
    slug,
    beforeRestore: async () => {
      await save();
      // A save already in flight can start a queued autosave as it finishes.
      while (inFlight.current) await inFlight.current;
      return (
        !blocked.current &&
        (currentMarkdown() ?? savedMarkdown.current) ===
          savedMarkdown.current &&
        (latestTitle.current.trim() || savedTitle.current) ===
          savedTitle.current
      );
    },
    onRestored: applyServer,
  });
  useShortcut("close", () => setPreview(null), {
    enabled: preview !== null && !versions.busy,
  });

  const node = findNode(sections, slug);
  const trail = ancestors(docs, doc);
  const project = doc.projectId
    ? projects.find((p) => p.id === doc.projectId)
    : undefined;
  const author = doc.updatedBy ? byId.get(doc.updatedBy) : undefined;
  const conflictAuthor = conflict?.updatedBy
    ? byId.get(conflict.updatedBy)
    : undefined;
  const previewAuthor = preview ? byHandle.get(preview.actor) : undefined;

  return (
    <article className="mx-auto w-full max-w-[824px] px-[22px] pb-36 sm:px-8">
      {/* The shared header position: title at the top left like every
          destination, actions at the right, the path and the last change on
          the meta line. The title has its full height on first paint. */}
      <header className="pt-[30px] pb-5 max-md:pt-5">
        <div className="flex flex-wrap items-start gap-x-4 gap-y-2">
          <div
            className={cx("min-w-0 flex-[1_1_auto] pb-1", preview && "hidden")}
          >
            <Textarea
              ref={titleRef}
              bare
              value={title}
              aria-label="Titel"
              placeholder="Ohne Titel"
              onChange={(event) => {
                const next = event.target.value.replace(/\n/g, " ");
                setTitle(next);
                latestTitle.current = next;
                schedule();
              }}
              onKeyDown={(event) => {
                if (
                  event.key === "Enter" ||
                  (event.key === "ArrowDown" && !event.shiftKey)
                ) {
                  const field = event.currentTarget;
                  if (
                    event.key === "ArrowDown" &&
                    field.selectionEnd < field.value.length
                  )
                    return;
                  event.preventDefault();
                  editor?.commands.focus("start");
                }
              }}
              onBlur={() => void save()}
              data-own-size
              className="-mb-[3px] w-full pb-[3px] text-page font-semibold text-text [field-sizing:content] max-md:text-[42px] max-md:leading-[46px]"
            />
          </div>
          {preview && (
            <h1 className="min-w-0 flex-[1_1_auto] pb-1 text-page font-semibold break-words text-text max-md:text-[42px] max-md:leading-[46px]">
              {preview.title || "Ohne Titel"}
            </h1>
          )}
          <div className="flex shrink-0 items-center gap-1 pt-2 max-md:pt-1.5">
            <Button
              variant="ghost"
              square
              aria-label="Versionen"
              title="Versionen"
              icon={<IconHistory />}
              onClick={async () => {
                await save();
                setHistoryOpen(true);
              }}
            />
            <Menu
              label="Dokument"
              trigger={
                <Button
                  variant="ghost"
                  square
                  aria-label="Mehr"
                  icon={<IconMore />}
                />
              }
              items={[
                {
                  label: "Unterdokument",
                  icon: <IconPlus size={14} />,
                  onSelect: () =>
                    node &&
                    void actions.create({
                      title: "Neues Dokument",
                      parent: node,
                      focus: "title",
                    }),
                },
                {
                  label: "Versionen",
                  icon: <IconHistory size={14} />,
                  onSelect: () => setHistoryOpen(true),
                },
                "separator",
                {
                  label: "Archivieren",
                  icon: <IconTrash size={14} />,
                  tone: "danger",
                  onSelect: async () => {
                    if (!node) return;
                    await save();
                    void actions.archive(node, slug);
                  },
                },
              ]}
            />
            {treeButton}
          </div>
        </div>
        <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1">
          <nav
            aria-label="Pfad"
            className="flex min-w-0 flex-1 items-center gap-1.5 text-meta font-medium text-text-2"
          >
            <Menu
              label="Projekt wählen"
              align="start"
              trigger={
                <button
                  type="button"
                  className="press -ml-2.5 flex h-8 min-w-0 shrink-0 items-center gap-1.5 rounded-full px-2.5 text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid"
                >
                  <IconFolder size={14} />
                  <span className="truncate">
                    {project?.name ?? "Allgemein"}
                  </span>
                </button>
              }
              items={[
                {
                  label: "Allgemein (kein Projekt)",
                  onSelect: () => void actions.setProject(slug, null),
                  disabled: !doc.projectId,
                },
                "separator",
                ...projects.map((p) => ({
                  label: p.name,
                  onSelect: () => void actions.setProject(slug, p.slug),
                  disabled: p.id === doc.projectId,
                })),
              ]}
            />
            {trail.map((parent) => (
              <span
                key={parent.id}
                className="flex min-w-0 items-center gap-1.5"
              >
                <span aria-hidden="true">/</span>
                <Link
                  to="/wiki/$slug"
                  params={{ slug: parent.slug }}
                  className="truncate rounded-[4px] outline-none hover-fine:text-text focus-visible:outline-solid"
                >
                  {parent.title}
                </Link>
              </span>
            ))}
          </nav>
          <p className="flex flex-wrap items-center gap-x-1 text-meta text-text-3">
            Zuletzt geändert
            {author && (
              <>
                {" "}
                von{" "}
                <ActorName actor={author} className="font-medium text-text" />
              </>
            )}{" "}
            am <time suppressHydrationWarning>{editedAt(doc.updatedAt)}</time>
          </p>
          <SaveStatus
            status={status}
            uploads={uploads}
            onRetry={() => void save()}
          />
        </div>
      </header>

      {conflict && (
        <div
          role="alert"
          className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[16px] bg-bernstein/10 px-4 py-3 text-meta shadow-[inset_0_0_0_1px_rgb(255_196_90/0.38)]"
        >
          <span className="min-w-0 flex-1 text-text">
            {conflictAuthor ? <ActorName actor={conflictAuthor} /> : "Jemand"}{" "}
            hat das Dokument geändert, während du geschrieben hast.
          </span>
          <span className="flex gap-1.5">
            <Button
              size="sm"
              onClick={() => {
                applyServer(conflict);
                blocked.current = false;
                setConflict(null);
                setStatus("idle");
              }}
            >
              Neue Fassung laden
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                base.current = conflict;
                blocked.current = false;
                setConflict(null);
                void save();
              }}
            >
              Meine behalten
            </Button>
          </span>
        </div>
      )}

      {preview && (
        <div
          role="status"
          className="glass-tile mt-2 flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[16px] px-4 py-3 text-meta"
        >
          <span className="min-w-0 flex-1 text-text-2">
            Fassung vom{" "}
            <time suppressHydrationWarning className="text-text">
              {editedAt(preview.at)}
            </time>
            {previewAuthor && (
              <>
                {" "}
                von <ActorName actor={previewAuthor} className="text-text" />
              </>
            )}
          </span>
          <span className="flex gap-1.5">
            <Button
              size="sm"
              disabled={versions.busy}
              onClick={async () => {
                if (await versions.restore(preview.id)) setPreview(null);
              }}
            >
              {versions.busy
                ? "Stellt her …"
                : "Diese Fassung wiederherstellen"}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={versions.busy}
              onClick={() => setPreview(null)}
            >
              Zurück
            </Button>
          </span>
        </div>
      )}

      {preview && (
        <section aria-label="Ältere Fassung" className="min-h-[50vh] pt-5">
          <StaticDoc markdown={preview.bodyMd} />
        </section>
      )}
      {!preview && <DocMemoryTop doc={doc} />}
      <div
        className={cx("min-h-[30vh]", preview && "hidden")}
        data-file-drop="editor"
      >
        {editor ? (
          <EditorContent editor={editor} />
        ) : (
          <StaticDoc markdown={initial.bodyMd} />
        )}
      </div>
      {!preview && <DocMemoryBottom doc={doc} />}

      <History
        open={historyOpen}
        onOpenChange={setHistoryOpen}
        slug={slug}
        docId={doc.id}
        onPreview={setPreview}
      />
    </article>
  );
}
