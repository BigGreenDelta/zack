import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useBlocker, useNavigate } from "@tanstack/react-router";
import type { Editor } from "@tiptap/core";
import type { Node as PMNode } from "@tiptap/pm/model";
import { t as message } from "@zack/i18n";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useMayEditIn, useRights } from "../groups/rights";
import { useLanguage, useT } from "../i18n";
import { useShortcut } from "../keyboard/registry";
import { ApiError, errorText, op, opKey } from "../lib/api";
import { useActors, useProjects, useWorkspaceLanguage } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { ActorName } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Textarea } from "../ui/Input";
import {
  IconArchive,
  IconCopy,
  IconDownload,
  IconFlag,
  IconForward,
  IconHistory,
  IconLink,
  IconMore,
  IconPin,
  IconPlus,
} from "../ui/icons";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { Tooltip } from "../ui/Tooltip";
import {
  backlinksQuery,
  copyText,
  docQuery,
  downloadMarkdown,
  isFresh,
  pageUrl,
  registerOpenPage,
  settleFresh,
  takeDocFocus,
  useWikiActions,
} from "./actions";
import { cachedPages } from "./all-pages";
import { DocMemoryBottom, DocMemoryTop } from "./DocMemory";
import { useSections } from "./DocTree";
import {
  parseMarkdown,
  serializeMarkdown,
  writeBack,
} from "./editor/extensions";
import { mergeMarkdown } from "./editor/merge";
import type { PickItem } from "./editor/SlashMenu";
import {
  applyMarkdown,
  StaticDoc,
  useWikiEditor,
  WikiEditor,
} from "./editor/useWikiEditor";
import { History, useRestoreVersion, type VersionPreview } from "./History";
import { MovePicker } from "./MovePicker";
import {
  ancestors,
  type DocDetail,
  editedAt,
  findNode,
  freeSlug,
  type Heading,
  matchesTitle,
  newDocTitleKey,
  outline,
  parseTime,
  type TreeNode,
} from "./model";
import { ReportDialog } from "./ReportDialog";
import { SuggestChange } from "./SuggestChange";
import { sendDraft } from "./send-draft";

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
  const t = useT();
  const [fresh, setFresh] = useState(false);
  useEffect(() => {
    if (status !== "saved") return;
    setFresh(true);
    const timer = setTimeout(() => setFresh(false), 1800);
    return () => clearTimeout(timer);
  }, [status]);
  if (uploads > 0)
    return (
      <span className="text-meta text-text-3">{t("webWiki.laedtHoch")}</span>
    );
  if (status === "error")
    return (
      <span className="flex items-center gap-1.5 text-meta text-danger">
        {t("webWiki.nichtGespeichert")}
        <button
          type="button"
          onClick={onRetry}
          className="press rounded-[6px] px-1.5 text-text underline-offset-2 outline-none hover-fine:underline focus-visible:outline-solid"
        >
          {t("webWiki.nochmal")}
        </button>
      </span>
    );
  const label =
    status === "saving" || status === "dirty"
      ? t("settings.saving")
      : t("webWiki.gespeichert");
  const visible = status === "saving" || status === "dirty" || fresh;
  return (
    <span
      aria-live="polite"
      className={cx(
        "text-meta whitespace-nowrap text-text-3 transition-opacity duration-300 motion-reduce:transition-none",
        visible ? "opacity-100" : "opacity-0",
      )}
    >
      {label}
    </span>
  );
}

/** Headings of the editor's document, cheap enough for every pause. */
function headingsOf(doc: PMNode) {
  const content: Parameters<typeof outline>[0]["content"] = [];
  doc.forEach((node) => {
    content.push({
      type: node.type.name,
      attrs: node.attrs,
      content: [{ text: node.textContent }],
    });
  });
  return outline({ content });
}

/** The DOM heading for an outline entry. */
function headingElement(root: HTMLElement | null, heading: Heading) {
  return root?.querySelectorAll<HTMLElement>(
    ":scope > h1, :scope > h2, :scope > h3, :scope > h4, :scope > h5, :scope > h6",
  )[heading.index];
}

function scrollToHeading(root: HTMLElement | null, heading: Heading) {
  const element = headingElement(root, heading);
  if (!element) return;
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  element.scrollIntoView({
    block: "start",
    behavior: reduce ? "auto" : "smooth",
  });
}

/** The heading the reader is in, for "Auf dieser Seite". */
function useActiveHeading(root: () => HTMLElement | null, headings: Heading[]) {
  const [active, setActive] = useState<number | null>(null);
  useEffect(() => {
    if (headings.length < 3) return;
    let frame = 0;
    const measure = () => {
      frame = 0;
      let current: number | null = null;
      for (const heading of headings) {
        const element = headingElement(root(), heading);
        if (element && element.getBoundingClientRect().top < 140)
          current = heading.index;
      }
      setActive(current ?? headings[0].index);
    };
    const onScroll = () => {
      frame ||= requestAnimationFrame(measure);
    };
    measure();
    window.addEventListener("scroll", onScroll, {
      passive: true,
      capture: true,
    });
    return () => {
      window.removeEventListener("scroll", onScroll, { capture: true });
      cancelAnimationFrame(frame);
    };
  }, [root, headings]);
  return active;
}

/**
 * One page: breadcrumb and actions, title, last change, the text (always
 * editable, saved by itself), Unterseiten and "Verlinkt von", with
 * "Auf dieser Seite" beside it on wide screens.
 */
export function DocPage({
  slug,
  treeButton,
}: {
  slug: string;
  /** Opens or shows the Seitenbaum. */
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
  const language = useLanguage();
  const t = useT();
  const client = useQueryClient();
  const navigate = useNavigate();
  // A fresh page changes its address once it has a title; the view stays.
  const [slug, setSlug] = useState(initial.slug);
  const slugRef = useRef(initial.slug);
  const { data: doc = initial } = useQuery(docQuery(slug));
  const { list: actors, byHandle } = useActors();
  const { list: projects } = useProjects();
  const { docs, sections } = useSections();
  const actions = useWikiActions();
  const { mayEdit } = useRights();
  /** Only to be read: changes are sent as a suggestion, never by themselves. */
  const viewOnly = !useMayEditIn(doc.project);
  const suggests = useRef(viewOnly);
  suggests.current = viewOnly;
  /** A suggestion is on its way: nothing else is sent until its answer. */
  const sending = useRef(false);

  const [title, setTitle] = useState(initial.title);
  const [status, setStatus] = useState<Status>("idle");
  const [uploads, setUploads] = useState(0);
  const [conflict, setConflict] = useState<DocDetail | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [reporting, setReporting] = useState(false);
  const [preview, setPreview] = useState<VersionPreview | null>(null);
  const [moving, setMoving] = useState<TreeNode | null>(null);
  const [headings, setHeadings] = useState(() =>
    outline(parseMarkdown(initial.bodyMd)),
  );
  const titleRef = useRef<HTMLTextAreaElement>(null);

  /** The server version the editor content is based on. */
  const base = useRef(initial);
  const savedMarkdown = useRef<string | null>(null);
  const savedTitle = useRef(initial.title);
  const latestTitle = useRef(initial.title);
  const latestDoc = useRef<Editor["state"]["doc"] | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const outlineTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const inFlight = useRef<Promise<void> | null>(null);
  const again = useRef(false);
  const blocked = useRef(false);
  const receive = useRef<(doc: DocDetail, retry?: boolean) => boolean>(null);
  const retries = useRef(0);

  const currentMarkdown = useCallback(() => {
    const json = latestDoc.current?.toJSON();
    return json ? serializeMarkdown(json) : null;
  }, []);
  /** The title as it would be saved (an emptied field keeps the old one). */
  const titleNow = useCallback(
    () => latestTitle.current.trim() || savedTitle.current,
    [],
  );

  /** Addresses the server refused (archived pages keep theirs). */
  const clashes = useRef(new Set<string>());
  /** The address a fresh page should move to, once its title is set. */
  const newDocTitle = message(useWorkspaceLanguage(), newDocTitleKey);
  const wantedSlug = useCallback(() => {
    const current = slugRef.current;
    if (!isFresh(current) || document.activeElement === titleRef.current)
      return undefined;
    const name = latestTitle.current.trim() || savedTitle.current;
    if (name === newDocTitle) return undefined;
    const taken = new Set(cachedPages(client).map((d) => d.slug));
    for (const slug of clashes.current) taken.add(slug);
    taken.delete(current);
    const next = freeSlug(name, taken);
    if (next === current) settleFresh(current);
    return next === current ? undefined : next;
  }, [client, newDocTitle]);

  const save = useCallback((): Promise<void> => {
    clearTimeout(timer.current);
    if (blocked.current || suggests.current || sending.current)
      return Promise.resolve();
    if (inFlight.current) {
      again.current = true;
      return inFlight.current;
    }
    const markdown = currentMarkdown() ?? savedMarkdown.current;
    const typedTitle = latestTitle.current;
    const nextTitle = titleNow();
    const newSlug = wantedSlug();
    if (markdown === null) return Promise.resolve();
    // Only what changed here is sent: an untouched text stays as stored.
    const bodyChanged = markdown !== savedMarkdown.current;
    const json = latestDoc.current?.toJSON();
    const stored = base.current.bodyMd;
    if (!bodyChanged && nextTitle === savedTitle.current && !newSlug) {
      retries.current = 0;
      setStatus((s) => (s === "dirty" || s === "saving" ? "saved" : s));
      return Promise.resolve();
    }
    setStatus("saving");
    const from = slugRef.current;
    const run = (async () => {
      try {
        const saved = await op("doc.update", {
          slug: from,
          // Blocks this edit left alone keep the text they were stored with.
          ...(bodyChanged
            ? {
                bodyMd:
                  stored === savedMarkdown.current || !json
                    ? markdown
                    : writeBack(stored, json),
              }
            : {}),
          expectedUpdatedAt: base.current.updatedAt,
          ...(nextTitle !== savedTitle.current ? { title: nextTitle } : {}),
          ...(newSlug ? { newSlug } : {}),
        });
        retries.current = 0;
        const renamed = saved.title !== savedTitle.current;
        // Someone else renamed the page and the title here was left alone
        // meanwhile: take theirs, or the next save would undo it.
        if (saved.title !== nextTitle && latestTitle.current === typedTitle) {
          latestTitle.current = saved.title;
          setTitle(saved.title);
        }
        const merged: DocDetail = { ...base.current, ...saved };
        savedTitle.current = saved.title;
        // An identical title edit can succeed as a no-op on a newer page.
        // Rebase any typing since the request before accepting its body.
        if (!bodyChanged && saved.bodyMd !== stored) {
          base.current = { ...base.current, title: saved.title };
          if (!receive.current?.(merged)) return;
        } else {
          base.current = merged;
          savedMarkdown.current = markdown;
        }
        blocked.current = false;
        client.setQueryData<DocDetail>(docQuery(saved.slug).queryKey, (prev) =>
          prev ? { ...prev, ...saved } : merged,
        );
        void client.invalidateQueries({
          queryKey: docQuery(saved.slug).queryKey,
        });
        if (saved.slug !== from) {
          settleFresh(from);
          slugRef.current = saved.slug;
          setSlug(saved.slug);
          void navigate({
            to: "/wiki/$slug",
            params: { slug: saved.slug },
            replace: true,
          });
        }
        if (renamed || saved.slug !== from)
          void client.invalidateQueries({ queryKey: opKey("doc.list") });
        void client.invalidateQueries({ queryKey: opKey("doc.history") });
        setStatus("saved");
      } catch (error) {
        if (error instanceof ApiError && error.code === "conflict") {
          const fresh = await op("doc.get", { slug: from }).catch(() => null);
          if (fresh && fresh.updatedAt === base.current.updatedAt && newSlug) {
            // Only the new address is taken: try the next number, or give
            // up after a few and keep the current one.
            clashes.current.add(newSlug);
            if (clashes.current.size > 4) settleFresh(from);
            again.current = true;
            return;
          }
          if (fresh) {
            again.current = !!receive.current?.(fresh, true);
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
  }, [client, navigate, currentMarkdown, titleNow, wantedSlug]);

  const schedule = useCallback(() => {
    if (blocked.current) return;
    setStatus((s) => (s === "conflict" ? s : "dirty"));
    clearTimeout(timer.current);
    if (suggests.current) return;
    timer.current = setTimeout(() => void save(), SAVE_DELAY);
  }, [save]);

  const node = findNode(sections, slug);
  const newSubpage = useCallback(
    async (editor?: Editor) => {
      if (suggests.current) return void toast(t("groups.viewOnly"));
      await save();
      const parent = docs.find((d) => d.slug === slugRef.current);
      if (!parent) return;
      if (!editor) return void actions.create({ parent });
      // From the text: link the new page where the cursor is, then open it.
      const created = await actions.create({ parent, open: false });
      if (!created) return;
      editor
        .chain()
        .focus()
        .insertContent([
          {
            type: "text",
            text: created.title,
            marks: [{ type: "link", attrs: { href: `/wiki/${created.slug}` } }],
          },
          { type: "text", text: " " },
        ])
        .run();
      await save();
      await navigate({ to: "/wiki/$slug", params: { slug: created.slug } });
    },
    [actions, docs, navigate, save, t],
  );

  const lookup = useCallback(
    async (query: string): Promise<PickItem[]> => {
      const q = query.trim();
      const fits = docs.filter(
        (d) => d.slug !== slugRef.current && (!q || matchesTitle(d.title, q)),
      );
      const pages = fits.slice(0, 6).map(
        (d): PickItem => ({
          id: `page-${d.id}`,
          group:
            fits.length > 6
              ? t("webWiki.pagesOf", { shown: 6, count: fits.length })
              : t("webWiki.pageGroup"),
          title: d.title,
          glyph: "▤",
          hint: d.project
            ? (projects.find((p) => p.slug === d.project)?.name ?? d.project)
            : t("webWiki.allgemein"),
          run: (e, range) => {
            // Linked now: the page keeps this address.
            settleFresh(d.slug);
            e.chain()
              .focus()
              .deleteRange(range)
              .insertContent([
                {
                  type: "text",
                  text: d.title,
                  marks: [{ type: "link", attrs: { href: `/wiki/${d.slug}` } }],
                },
                { type: "text", text: " " },
              ])
              .run();
          },
        }),
      );
      const people = actors
        .filter(
          (a) =>
            !q ||
            matchesTitle(a.name, q) ||
            a.handle.toLowerCase().startsWith(q.toLowerCase()),
        )
        .slice(0, 5)
        .map(
          (a): PickItem => ({
            id: `person-${a.id}`,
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
          }),
        );
      const linkItem = (
        id: string,
        group: string,
        text: string,
        href: string,
        glyph: string,
        hint?: string,
      ): PickItem => ({
        id,
        group,
        title: text,
        glyph,
        hint,
        run: (e, range) =>
          e
            .chain()
            .focus()
            .deleteRange(range)
            .insertContent([
              {
                type: "text",
                text,
                marks: [{ type: "link", attrs: { href } }],
              },
              { type: "text", text: " " },
            ])
            .run(),
      });
      let tasks: PickItem[] = [];
      let found: PickItem[] = [];
      if (q) {
        const hits = await op("search", { query: q, limit: 5 }).catch(
          () => null,
        );
        tasks = (hits?.tasks ?? []).map((task) =>
          linkItem(
            `task-${task.num}`,
            t("webWiki.tasksGroup"),
            `Z-${task.num} ${task.title}`,
            `/?t=${task.num}`,
            "☐",
          ),
        );
        found = (hits?.projects ?? []).map((p) =>
          linkItem(
            `project-${p.slug}`,
            t("nav.projects"),
            p.name,
            `/projekte/${p.slug}`,
            "▦",
          ),
        );
      } else
        found = projects
          .slice(0, 4)
          .map((p) =>
            linkItem(
              `project-${p.slug}`,
              t("nav.projects"),
              p.name,
              `/projekte/${p.slug}`,
              "▦",
            ),
          );
      return [...pages, ...tasks, ...found, ...people];
    },
    [actors, docs, projects, t],
  );

  const people = useMemo(
    () => new Map(actors.map((a) => [a.handle.toLowerCase(), a.name])),
    [actors],
  );

  const { editor, callbacks } = useWikiEditor({
    markdown: initial.bodyMd,
    onChange: (current) => {
      latestDoc.current = current.state.doc;
      schedule();
      clearTimeout(outlineTimer.current);
      outlineTimer.current = setTimeout(
        () => setHeadings(headingsOf(current.state.doc)),
        400,
      );
    },
    onUploads: (delta) => setUploads((n) => n + delta),
    onLeaveTop: () => {
      const field = titleRef.current;
      field?.focus();
      field?.setSelectionRange(field.value.length, field.value.length);
    },
    onNewSubpage: (e) => void newSubpage(e),
    lookup,
    people: () => people,
  });

  // The normalised Markdown of what the editor shows is the saved baseline,
  // so opening a page never writes it back.
  useEffect(() => {
    if (!editor) return;
    latestDoc.current = editor.state.doc;
    savedMarkdown.current ??= currentMarkdown();
  }, [editor, currentMarkdown]);

  // Just created here: the title is selected, typing replaces it.
  useEffect(() => {
    if (!editor) return;
    const target = takeDocFocus(slug);
    if (target === "body") editor.commands.focus("start");
    if (target === "title") {
      titleRef.current?.focus();
      titleRef.current?.select();
    }
  }, [editor, slug]);

  /**
   * Takes a server version as the baseline, field by field: text and title
   * changed here are kept when `keepMine` (the next save sends them);
   * everything else follows the server, the text in place (cursor stays),
   * the title with its selection.
   */
  const reconcile = useCallback(
    (next: DocDetail, keepMine: boolean, merged?: string) => {
      if (!editor) return;
      const bodyMine = keepMine && currentMarkdown() !== savedMarkdown.current;
      const titleMine = keepMine && titleNow() !== savedTitle.current;
      if (!bodyMine || merged !== undefined) {
        applyMarkdown(editor, merged ?? next.bodyMd, keepMine);
        latestDoc.current = editor.state.doc;
        setHeadings(headingsOf(editor.state.doc));
      }
      if (!titleMine && latestTitle.current !== next.title) {
        const field = titleRef.current;
        const focused = field && document.activeElement === field;
        const [from, to] = [field?.selectionStart, field?.selectionEnd];
        latestTitle.current = next.title;
        setTitle(next.title);
        if (focused)
          requestAnimationFrame(() =>
            field.setSelectionRange(
              Math.min(from ?? 0, next.title.length),
              Math.min(to ?? 0, next.title.length),
            ),
          );
      }
      base.current = next;
      savedMarkdown.current = bodyMine
        ? serializeMarkdown(parseMarkdown(next.bodyMd))
        : currentMarkdown();
      savedTitle.current = next.title;
    },
    [editor, currentMarkdown, titleNow],
  );
  // Both live updates and a lost race at save time rebase the latest draft,
  // including anything typed while the request was in flight.
  receive.current = (next, retry) => {
    if (!editor) return false;
    const old = base.current;
    const titleClash =
      next.title !== old.title &&
      titleNow() !== savedTitle.current &&
      (suggests.current || titleNow() !== next.title);
    let merged: string | null | undefined;
    if (
      next.bodyMd !== old.bodyMd &&
      currentMarkdown() !== savedMarkdown.current
    )
      merged = suggests.current
        ? null
        : mergeMarkdown(
            old.bodyMd,
            writeBack(old.bodyMd, editor.getJSON()),
            next.bodyMd,
          );
    if (
      blocked.current ||
      titleClash ||
      merged === null ||
      (retry && ++retries.current > 4)
    ) {
      retries.current = 0;
      blocked.current = true;
      clearTimeout(timer.current);
      setConflict(next);
      setStatus("conflict");
      return false;
    }
    reconcile(next, true, merged);
    return true;
  };
  useEffect(() => {
    if (!editor || doc.updatedAt === base.current.updatedAt || inFlight.current)
      return;
    if (parseTime(doc.updatedAt) < parseTime(base.current.updatedAt)) return;
    receive.current?.(doc);
  }, [doc, editor]);

  // Edit now, where it was View: what was to be a suggestion is saved.
  const wasViewOnly = useRef(viewOnly);
  useEffect(() => {
    if (wasViewOnly.current && !viewOnly) void save();
    wasViewOnly.current = viewOnly;
  }, [viewOnly, save]);

  // Pending changes are saved when leaving the page or the tab.
  useEffect(() => {
    const flush = () => {
      if (document.visibilityState === "hidden") void save();
    };
    const warn = (event: BeforeUnloadEvent) => {
      const pending =
        currentMarkdown() !== savedMarkdown.current ||
        titleNow() !== savedTitle.current;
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
  }, [save, currentMarkdown, titleNow]);

  /** Saves what is pending; true once everything here is on the server. */
  const settle = useCallback(async () => {
    await save();
    // A save already in flight can start a queued autosave as it finishes.
    while (inFlight.current) await inFlight.current;
    return (
      !blocked.current &&
      (currentMarkdown() ?? savedMarkdown.current) === savedMarkdown.current &&
      titleNow() === savedTitle.current
    );
  }, [save, currentMarkdown, titleNow]);
  /** Leaving keeps a draft that is not on the server: say why, stay. */
  const leave = useCallback(async () => {
    if (await settle()) return true;
    toast.error(
      blocked.current
        ? t("webWiki.waehleZuerstNeueFassung")
        : suggests.current
          ? t("groups.suggestionFirst")
          : t("webWiki.deineAenderungenSindNoch"),
    );
    return false;
  }, [settle, t]);
  useBlocker({
    // The page's own new address after its first title is no leaving.
    shouldBlockFn: async ({ next }) =>
      next.pathname !== `/wiki/${slugRef.current}` && !(await leave()),
    enableBeforeUnload: false,
  });
  useEffect(() => registerOpenPage(leave), [leave]);

  const suggest = async () => {
    if (sending.current) return;
    const markdown = currentMarkdown();
    const json = latestDoc.current?.toJSON();
    const { bodyMd: stored, updatedAt } = base.current;
    const bodyMd =
      markdown === null || markdown === savedMarkdown.current
        ? undefined
        : stored === savedMarkdown.current || !json
          ? markdown
          : writeBack(stored, json);
    const typed = titleNow();
    const title = typed === savedTitle.current ? undefined : typed;
    const reset = () => {
      reconcile(base.current, false);
      setStatus("idle");
    };
    if (bodyMd === undefined && title === undefined) return reset();
    sending.current = true;
    try {
      const { answer, typedOn } = await sendDraft(latestDoc, latestTitle, () =>
        op("doc.update", {
          slug,
          bodyMd,
          title,
          expectedUpdatedAt: updatedAt,
        }),
      );
      // Edit since then: it was saved, not suggested.
      if (!("suggested" in answer))
        base.current = { ...base.current, ...answer };
      // Typed on meanwhile, or asked which version counts: it stays unsent.
      if (!blocked.current) {
        reconcile(base.current, typedOn);
        if (!typedOn) setStatus("idle");
      }
      void client.invalidateQueries({ queryKey: docQuery(slug).queryKey });
      if ("suggested" in answer)
        toast(
          t("groups.suggestionSent", {
            name:
              byHandle.get(answer.recipient ?? "")?.name ??
              `@${answer.recipient}`,
          }),
        );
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
      toast.error(errorText(error, language));
    } finally {
      sending.current = false;
      // Edit since then: the rest is saved, not suggested.
      void save();
    }
  };

  useShortcut("wiki.save", () => void (viewOnly ? suggest() : save()));
  const versions = useRestoreVersion({
    slug,
    beforeRestore: settle,
    onRestored: (next) => reconcile(next, false),
  });
  useShortcut("close", () => setPreview(null), {
    enabled: preview !== null && !versions.busy,
  });

  const textRoot = useCallback(
    () => (editor && !editor.isDestroyed ? editor.view.dom : null),
    [editor],
  );
  const active = useActiveHeading(textRoot, headings);
  const { data: backlinks = [] } = useQuery(backlinksQuery(slug));

  const trail = ancestors(docs, doc);
  const project = doc.project
    ? projects.find((p) => p.slug === doc.project)
    : undefined;
  const editorActor = doc.editor ? byHandle.get(doc.editor) : undefined;
  const conflictAuthor = conflict?.editor
    ? byHandle.get(conflict.editor)
    : undefined;
  const previewAuthor = preview ? byHandle.get(preview.actor) : undefined;
  const pinned = !!doc.pinnedAt;
  const children = node?.children ?? [];
  const showToc = headings.length >= 3 && !preview;

  const exportMarkdown = () => currentMarkdown() ?? doc.bodyMd;
  const pinItem = {
    label: pinned ? t("webWiki.loesen") : t("webWiki.anheften"),
    icon: <IconPin size={14} />,
    onSelect: () => void actions.setPinned(doc, !pinned),
  };

  return (
    <div className="flex justify-center gap-10 px-6 sm:px-12">
      <article
        aria-label={title || t("webWiki.ohneTitel")}
        className="w-full max-w-[740px] min-w-0 pb-28"
      >
        {/* One quiet line: where the page sits, and what you can do with it. */}
        <div className="flex min-h-11 items-center gap-2 pt-2.5">
          <nav
            aria-label={t("webWiki.pfad")}
            className="-ml-1.5 flex min-w-0 flex-1 items-center gap-0.5 overflow-hidden text-[13.5px] text-text-2"
          >
            <Link
              to="/wiki"
              className="shrink-0 rounded-[6px] px-1.5 py-1 outline-none transition-colors duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid max-sm:hidden"
            >
              {t("nav.wiki")}
            </Link>
            <span
              aria-hidden="true"
              className="shrink-0 text-text-3 max-sm:hidden"
            >
              /
            </span>
            {viewOnly ? (
              <span className="min-w-0 truncate px-1.5">{project?.name}</span>
            ) : (
              <Menu
                label={t("webWiki.projektDerSeiteAendern")}
                align="start"
                trigger={
                  <button
                    type="button"
                    className="flex h-7 max-w-full min-w-0 shrink items-center gap-1.5 rounded-[6px] px-1.5 text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid data-[popup-open]:bg-fill-2"
                  >
                    <span className="truncate">
                      {project?.name ?? t("webWiki.allgemein")}
                    </span>
                  </button>
                }
                items={[
                  {
                    label: t("webWiki.allgemeinKeinProjekt"),
                    onSelect: () =>
                      node &&
                      void actions.move(node, {
                        kind: "section",
                        project: null,
                      }),
                    disabled: !doc.project && !doc.parentId,
                  },
                  "separator",
                  ...projects
                    .filter((p) => mayEdit(p.slug))
                    .map((p) => ({
                      label: p.name,
                      onSelect: () =>
                        node &&
                        void actions.move(node, {
                          kind: "section",
                          project: p.slug,
                        }),
                      disabled: p.slug === doc.project && !doc.parentId,
                    })),
                ]}
              />
            )}
            {trail.map((parent, index) => (
              <span
                key={parent.id}
                className={cx(
                  "flex min-w-0 items-center gap-1",
                  // Narrow: only the direct parent.
                  index < trail.length - 1 && "max-md:hidden",
                )}
              >
                <span aria-hidden="true" className="shrink-0 text-text-3">
                  /
                </span>
                <Link
                  to="/wiki/$slug"
                  params={{ slug: parent.slug }}
                  className="truncate rounded-[6px] px-1.5 py-1 outline-none transition-colors duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid"
                >
                  {parent.title}
                </Link>
              </span>
            ))}
            <span
              aria-hidden="true"
              className="shrink-0 text-text-3 max-md:hidden"
            >
              /
            </span>
            <span
              aria-current="page"
              className="min-w-0 truncate px-1.5 text-text max-md:hidden"
            >
              {title || t("webWiki.ohneTitel")}
            </span>
          </nav>
          <div className="flex shrink-0 items-center gap-0.5">
            {showToc && (
              <div className="@min-[1000px]:hidden">
                <Menu
                  label={t("webWiki.inhalt")}
                  trigger={
                    <Button variant="ghost" size="sm">
                      {t("webWiki.inhalt")}
                    </Button>
                  }
                  items={headings.map((heading) => ({
                    label: `${heading.level > 1 ? "  ".repeat(heading.level - 1) : ""}${heading.text}`,
                    onSelect: () => scrollToHeading(textRoot(), heading),
                  }))}
                />
              </div>
            )}
            <Tooltip
              content={pinned ? t("webWiki.loesen") : t("webWiki.anheften")}
            >
              <Button
                variant="ghost"
                square
                aria-label={
                  pinned ? t("webWiki.loesen") : t("webWiki.anheften")
                }
                aria-pressed={pinned}
                icon={<IconPin />}
                onClick={() => void actions.setPinned(doc, !pinned)}
                size="sm"
                className={cx("max-sm:hidden", pinned && "text-strom-ink")}
              />
            </Tooltip>
            <Tooltip content={t("webWiki.versionen")}>
              <Button
                variant="ghost"
                square
                size="sm"
                aria-label={t("webWiki.versionen")}
                icon={<IconHistory />}
                onClick={async () => {
                  await save();
                  setHistoryOpen(true);
                }}
                className="max-sm:hidden"
              />
            </Tooltip>
            <Menu
              label={t("webWiki.seite")}
              trigger={
                <Button
                  variant="ghost"
                  square
                  size="sm"
                  aria-label={t("webWiki.mehrZurSeite")}
                  icon={<IconMore />}
                />
              }
              items={[
                ...(viewOnly
                  ? []
                  : [
                      {
                        label: t("webWiki.neueUnterseite"),
                        icon: <IconPlus size={14} />,
                        onSelect: () => void newSubpage(),
                      },
                    ]),
                pinItem,
                {
                  label: t("webWiki.linkKopieren"),
                  icon: <IconLink size={14} />,
                  onSelect: () =>
                    void copyText(pageUrl(slug), t("webWiki.linkCopied"), t),
                },
                ...(viewOnly
                  ? []
                  : [
                      {
                        label: t("webWiki.verschieben"),
                        icon: <IconForward size={14} />,
                        onSelect: () => node && setMoving(node),
                      },
                    ]),
                {
                  label: t("webWiki.versionen"),
                  icon: <IconHistory size={14} />,
                  onSelect: async () => {
                    await save();
                    setHistoryOpen(true);
                  },
                },
                {
                  label: t("pageReview.report"),
                  icon: <IconFlag size={14} />,
                  onSelect: () => setReporting(true),
                },
                "separator",
                {
                  label: t("webWiki.alsMarkdownHerunterladen"),
                  icon: <IconDownload size={14} />,
                  onSelect: () =>
                    downloadMarkdown(
                      slug,
                      title || doc.title,
                      exportMarkdown(),
                    ),
                },
                {
                  label: t("webWiki.markdownKopieren"),
                  icon: <IconCopy size={14} />,
                  onSelect: () =>
                    void copyText(
                      exportMarkdown(),
                      t("webWiki.markdownCopied"),
                      t,
                    ),
                },
                ...(viewOnly
                  ? []
                  : [
                      "separator" as const,
                      {
                        label: t("webWiki.archivieren"),
                        icon: <IconArchive size={14} />,
                        tone: "danger" as const,
                        onSelect: () =>
                          node && void actions.archive(node, slug),
                      },
                    ]),
              ]}
            />
            {treeButton}
          </div>
        </div>

        <header className="pt-8 pb-5 sm:pt-12">
          {preview ? (
            <h1 className="text-[30px] leading-[1.15] font-bold tracking-[-0.025em] break-words text-text sm:text-[36px]">
              {preview.title || t("webWiki.ohneTitel")}
            </h1>
          ) : (
            <Textarea
              ref={titleRef}
              bare
              rows={1}
              value={title}
              aria-label={t("errors.fieldTitle")}
              placeholder={t("webWiki.ohneTitel")}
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
              className="-mb-[3px] w-full resize-none pb-[3px] text-[30px] leading-[1.15] font-bold tracking-[-0.025em] text-text [field-sizing:content] placeholder:text-text-3 sm:text-[36px]"
            />
          )}
          <p className="mt-3 flex flex-wrap items-center gap-x-1.5 gap-y-1 text-meta text-text-3">
            {preview ? (
              <>
                {t("webWiki.fassungVom")}{" "}
                <time suppressHydrationWarning className="text-text-2">
                  {editedAt(preview.at, language)}
                </time>
                {previewAuthor && (
                  <>
                    {" "}
                    {t("webWiki.von")}{" "}
                    <ActorName actor={previewAuthor} className="text-text-2" />
                  </>
                )}
              </>
            ) : (
              <>
                {project && (
                  <>
                    <Link
                      to="/projekte/$slug"
                      params={{ slug: project.slug }}
                      className="rounded-[4px] font-medium text-text-2 outline-none hover-fine:text-text hover-fine:underline focus-visible:outline-solid"
                    >
                      {project.name}
                    </Link>
                    <span aria-hidden="true">·</span>
                  </>
                )}
                {doc.kind === "playbook" && (
                  <>
                    <span className="font-medium text-text-2">
                      {t("webWiki.playbook")}
                    </span>
                    <span aria-hidden="true">·</span>
                  </>
                )}
                {t("webWiki.geaendert")}
                {editorActor && (
                  <>
                    {" "}
                    {t("webWiki.von")}{" "}
                    <ActorName
                      actor={editorActor}
                      className="font-medium text-text-2"
                    />
                  </>
                )}
                <span aria-hidden="true">·</span>
                <time
                  dateTime={new Date(parseTime(doc.updatedAt)).toISOString()}
                  title={editedAt(doc.updatedAt, language)}
                  suppressHydrationWarning
                >
                  {timeAgo(
                    new Date(parseTime(doc.updatedAt)).toISOString(),
                    undefined,
                    language,
                  )}
                </time>
                <span className="ml-2 inline-flex">
                  {(!viewOnly || uploads > 0) && (
                    <SaveStatus
                      status={status}
                      uploads={uploads}
                      onRetry={() => void save()}
                    />
                  )}
                </span>
              </>
            )}
          </p>
        </header>

        {viewOnly && !preview && !conflict && (
          <SuggestChange
            changed={status === "dirty"}
            onSend={suggest}
            onDiscard={() => {
              reconcile(doc, false);
              setStatus("idle");
            }}
          />
        )}

        {conflict && (
          <div
            role="alert"
            className="mb-4 flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[16px] bg-bernstein/10 px-4 py-3 text-meta shadow-[inset_0_0_0_1px_rgb(from_var(--color-bernstein)_r_g_b/0.38)]"
          >
            <span className="min-w-0 flex-1 text-text">
              {conflictAuthor ? (
                <ActorName actor={conflictAuthor} />
              ) : (
                t("webWiki.jemand")
              )}{" "}
              {t("webWiki.hatDieSeiteGeaendert")}
            </span>
            <span className="flex gap-1.5">
              <Button
                size="sm"
                onClick={() => {
                  reconcile(conflict, false);
                  blocked.current = false;
                  setConflict(null);
                  setStatus("idle");
                }}
              >
                {t("webWiki.neueFassungLaden")}
              </Button>
              <Button
                size="sm"
                variant="ghost"
                onClick={() => {
                  reconcile(conflict, true);
                  blocked.current = false;
                  setConflict(null);
                  if (viewOnly) setStatus("dirty");
                  void save();
                }}
              >
                {t("webWiki.meineBehalten")}
              </Button>
            </span>
          </div>
        )}

        {preview && (
          <div
            role="status"
            className="glass-tile mb-4 flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[16px] px-4 py-3 text-meta"
          >
            <span className="min-w-0 flex-1 text-text-2">
              {t("webWiki.aeltereFassungNurZum")}
            </span>
            <span className="flex gap-1.5">
              {!viewOnly && (
                <Button
                  size="sm"
                  disabled={versions.busy}
                  onClick={async () => {
                    if (await versions.restore(preview.id)) setPreview(null);
                  }}
                >
                  {versions.busy
                    ? t("webWiki.stelltHer")
                    : t("webWiki.dieseFassungWiederherstellen")}
                </Button>
              )}
              <Button
                size="sm"
                variant="ghost"
                disabled={versions.busy}
                onClick={() => setPreview(null)}
              >
                {t("webWiki.zurueck")}
              </Button>
            </span>
          </div>
        )}

        {preview && (
          <section
            aria-label={t("webWiki.aeltereFassung")}
            className="min-h-[40vh]"
          >
            <StaticDoc markdown={preview.bodyMd} />
          </section>
        )}
        {!preview && <DocMemoryTop doc={doc} />}
        <div className={cx("min-h-[30vh]", preview && "hidden")}>
          {editor ? (
            <WikiEditor editor={editor} callbacks={callbacks} />
          ) : (
            <StaticDoc markdown={initial.bodyMd} />
          )}
        </div>
        {!preview && <DocMemoryBottom doc={doc} />}

        {!preview && (children.length > 0 || backlinks.length > 0) && (
          <footer className="mt-14 grid gap-8 border-t border-line pt-6">
            {children.length > 0 && (
              <section aria-labelledby="wiki-children">
                <div className="mb-2 flex items-center justify-between">
                  <h2
                    id="wiki-children"
                    className="text-meta font-semibold text-text-2"
                  >
                    {t("webWiki.unterseiten")}
                  </h2>
                  {!viewOnly && (
                    <Button
                      variant="ghost"
                      size="sm"
                      icon={<IconPlus size={14} />}
                      onClick={() => void newSubpage()}
                    >
                      {t("webWiki.neueUnterseite")}
                    </Button>
                  )}
                </div>
                <ul className="grid gap-0.5">
                  {children.map((child) => (
                    <PageRow
                      key={child.id}
                      slug={child.slug}
                      title={child.title}
                    />
                  ))}
                </ul>
              </section>
            )}
            {backlinks.length > 0 && (
              <section aria-labelledby="wiki-backlinks">
                <h2
                  id="wiki-backlinks"
                  className="mb-2 text-meta font-semibold text-text-2"
                >
                  {t("webWiki.verlinktVon")}
                </h2>
                <ul className="grid gap-0.5">
                  {backlinks.map((link) => (
                    <PageRow
                      key={link.slug}
                      slug={link.slug}
                      title={link.title}
                      detail={
                        link.project
                          ? (projects.find((p) => p.slug === link.project)
                              ?.name ?? link.project)
                          : undefined
                      }
                    />
                  ))}
                </ul>
              </section>
            )}
          </footer>
        )}

        <History
          open={historyOpen}
          onOpenChange={setHistoryOpen}
          slug={slug}
          onPreview={setPreview}
        />
        <ReportDialog
          open={reporting}
          onOpenChange={setReporting}
          page={{ slug, title: title || doc.title }}
        />
        <MovePicker
          node={moving}
          onClose={() => setMoving(null)}
          onMove={(target) => {
            if (moving) void actions.move(moving, target);
            setMoving(null);
          }}
        />
      </article>

      {showToc && (
        <nav
          aria-label={t("webWiki.aufDieserSeite")}
          className="sticky top-0 hidden max-h-[calc(100dvh-var(--bar)-var(--desks))] w-[200px] shrink-0 self-start overflow-y-auto pt-[72px] classic:pt-[124px] pb-10 @min-[1000px]:block"
        >
          <p className="mb-2 px-2 text-[12.5px] font-semibold text-text-3">
            {t("webWiki.aufDieserSeite")}
          </p>
          <ul className="grid gap-px">
            {headings.map((heading) => (
              <li key={`${heading.index}-${heading.text}`}>
                <button
                  type="button"
                  onClick={() => scrollToHeading(textRoot(), heading)}
                  aria-current={
                    active === heading.index ? "location" : undefined
                  }
                  className={cx(
                    "w-full truncate rounded-[8px] py-1 pr-2 text-left text-[13px] leading-5 outline-none transition-colors duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid",
                    heading.level === 1 && "pl-2",
                    heading.level === 2 && "pl-4",
                    heading.level === 3 && "pl-6",
                    active === heading.index
                      ? "font-medium text-text"
                      : "text-text-3",
                  )}
                >
                  {heading.text}
                </button>
              </li>
            ))}
          </ul>
        </nav>
      )}
    </div>
  );
}

function PageRow({
  slug,
  title,
  detail,
}: {
  slug: string;
  title: string;
  detail?: string;
}) {
  const t = useT();
  return (
    <li>
      <Link
        to="/wiki/$slug"
        params={{ slug }}
        className="-mx-2.5 flex h-9 items-center gap-2.5 rounded-[10px] px-2.5 text-[14.5px] font-medium text-text outline-none transition-colors duration-150 hover-fine:bg-fill-1 focus-visible:outline-solid pointer-coarse:h-11"
      >
        <span aria-hidden="true" className="text-text-3">
          ▤
        </span>
        <span className="min-w-0 flex-1 truncate">
          {title || t("webWiki.ohneTitel")}
        </span>
        {detail && (
          <span className="shrink-0 text-[12.5px] text-text-3">{detail}</span>
        )}
      </Link>
    </li>
  );
}
