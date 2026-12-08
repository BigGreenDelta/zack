import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import {
  type DragEvent,
  type KeyboardEvent,
  type ReactNode,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useShortcut } from "../keyboard/registry";
import { opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import { cx } from "../ui/cx";
import {
  IconChevron,
  IconMore,
  IconPlus,
  IconSearch,
  IconTrash,
  IconWiki,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { Menu } from "../ui/Menu";
import { docsQuery, type Target, useWikiActions } from "./actions";
import { onNewDocRequest } from "./layout-state";
import { MemoryViewLinks } from "./MemoryViews";
import {
  ancestors,
  buildSections,
  type Section,
  type TreeNode,
  visibleRows,
} from "./model";

const COLLAPSED_KEY = "zack.wiki.collapsed";
const DRAG_TYPE = "application/x-zack-doc";

type Creating = { parent: TreeNode | null; project: string | null };
type Drop = { id: string; zone: "before" | "inside" | "after" } | null;

function useCollapsed() {
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());
  useEffect(() => {
    try {
      const stored = JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? "[]");
      if (Array.isArray(stored)) setCollapsed(new Set(stored.map(String)));
    } catch {
      // Unreadable storage: everything starts expanded.
    }
  }, []);
  const update = (next: Set<string>) => {
    setCollapsed(next);
    try {
      localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...next]));
    } catch {
      // Private mode: the tree still works, it just forgets.
    }
  };
  return [collapsed, update] as const;
}

/** The documents as sections and trees, from the cached list. */
export function useSections() {
  const { data: docs = [] } = useQuery(docsQuery);
  const { list: projects } = useProjects();
  const sections = useMemo(
    () => buildSections(docs, projects),
    [docs, projects],
  );
  return { docs, sections };
}

const rowBase =
  "group/row relative flex h-[34px] items-center rounded-[10px] text-[14px] font-medium outline-none transition-colors duration-150 pointer-coarse:h-11 pointer-coarse:text-body";

/**
 * The document tree: sections per project, nested and collapsible, arrow-key
 * navigable, drag to move (or ⌘⇧ + arrows), inline new documents, search.
 */
export function DocTree({
  current,
  searchRef,
  onNavigate,
}: {
  current?: string;
  searchRef?: React.RefObject<HTMLInputElement | null>;
  /** Called after a document link was followed (closes the phone drawer). */
  onNavigate?: () => void;
}) {
  const { docs, sections } = useSections();
  const actions = useWikiActions();
  const [collapsed, setCollapsed] = useCollapsed();
  const [creating, setCreating] = useState<Creating | null>(null);
  const [focused, setFocused] = useState<string | undefined>(current);
  const [dragging, setDragging] = useState<TreeNode | null>(null);
  const [drop, setDrop] = useState<Drop>(null);
  const [sectionDrop, setSectionDrop] = useState<string | null | undefined>();
  const [query, setQuery] = useState("");
  const treeRef = useRef<HTMLDivElement>(null);

  // The open document's ancestors are always expanded.
  const open = useMemo(() => {
    const doc = docs.find((d) => d.slug === current);
    return new Set(doc ? ancestors(docs, doc).map((d) => d.id) : []);
  }, [docs, current]);
  const shown = useMemo(
    () => new Set([...collapsed].filter((id) => !open.has(id))),
    [collapsed, open],
  );
  const rows = useMemo(() => visibleRows(sections, shown), [sections, shown]);
  const bySlug = useMemo(
    () => new Map(rows.map((row) => [row.node.slug, row])),
    [rows],
  );

  useEffect(() => {
    if (current) setFocused(current);
  }, [current]);

  const focusRow = (slug: string | undefined) => {
    if (!slug) return;
    setFocused(slug);
    treeRef.current
      ?.querySelector<HTMLElement>(`[data-slug="${CSS.escape(slug)}"]`)
      ?.focus();
  };
  const toggle = (node: TreeNode, expand?: boolean) => {
    const next = new Set(collapsed);
    const isCollapsed = shown.has(node.id);
    if (expand ?? isCollapsed) next.delete(node.id);
    else next.add(node.id);
    setCollapsed(next);
  };

  const startCreate = (parent: TreeNode | null, project: string | null) => {
    if (parent) toggle(parent, true);
    setCreating({ parent, project: parent ? parent.project : project });
  };
  useShortcut("wiki.new", () => {
    const doc = docs.find((d) => d.slug === current);
    startCreate(null, doc?.project ?? null);
  });
  const startCreateRef = useRef(startCreate);
  startCreateRef.current = startCreate;
  useEffect(
    () =>
      onNewDocRequest(() => {
        const doc = docs.find((d) => d.slug === current);
        startCreateRef.current(null, doc?.project ?? null);
      }),
    [docs, current],
  );
  useShortcut("wiki.move", (event) => {
    const row = bySlug.get(focused ?? current ?? "");
    if (!row) return;
    const { node, parent } = row;
    const siblings =
      parent?.children ??
      sections.find((s) => s.project === node.project)?.nodes ??
      [];
    const index = siblings.findIndex((n) => n.id === node.id);
    let target: Target | undefined;
    if (event.key === "ArrowUp" && index > 0)
      target = {
        kind: "before",
        sibling: siblings[index - 1],
        parent: parent ?? null,
      };
    if (event.key === "ArrowDown" && index < siblings.length - 1)
      target = {
        kind: "after",
        sibling: siblings[index + 1],
        parent: parent ?? null,
      };
    if (event.key === "ArrowRight" && index > 0)
      target = { kind: "inside", parent: siblings[index - 1] };
    if (event.key === "ArrowLeft" && parent) {
      const grand = bySlug.get(parent.slug)?.parent ?? null;
      target = { kind: "after", sibling: parent, parent: grand };
    }
    if (!target) return;
    if (target.kind === "inside") toggle(target.parent, true);
    void actions.move(node, target, sections).then(() => focusRow(node.slug));
  });

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const index = rows.findIndex((r) => r.node.slug === focused);
    const row = rows[index];
    const handled = () => {
      event.preventDefault();
      event.stopPropagation();
    };
    if (event.key === "ArrowDown") {
      handled();
      focusRow(rows[Math.min(rows.length - 1, index + 1)]?.node.slug);
    } else if (event.key === "ArrowUp") {
      handled();
      focusRow(rows[Math.max(0, index - 1)]?.node.slug);
    } else if (event.key === "Home") {
      handled();
      focusRow(rows[0]?.node.slug);
    } else if (event.key === "End") {
      handled();
      focusRow(rows.at(-1)?.node.slug);
    } else if (event.key === "ArrowRight" && row) {
      handled();
      if (row.node.children.length && shown.has(row.node.id))
        toggle(row.node, true);
      else if (row.node.children.length) focusRow(row.node.children[0].slug);
    } else if (event.key === "ArrowLeft" && row) {
      handled();
      if (
        row.node.children.length &&
        !shown.has(row.node.id) &&
        !open.has(row.node.id)
      )
        toggle(row.node, false);
      else if (row.parent) focusRow(row.parent.slug);
    }
  };

  const dropTarget = (
    row: (typeof rows)[number],
    zone: "before" | "inside" | "after",
  ): Target =>
    zone === "inside"
      ? { kind: "inside", parent: row.node }
      : { kind: zone, sibling: row.node, parent: row.parent ?? null };

  const canDropOn = (node: TreeNode) => {
    if (!dragging) return false;
    const blocked = new Set<string>();
    const walk = (n: TreeNode) => {
      blocked.add(n.id);
      n.children.forEach(walk);
    };
    walk(dragging);
    return !blocked.has(node.id);
  };

  const onRowDragOver = (event: DragEvent, row: (typeof rows)[number]) => {
    if (!dragging || !event.dataTransfer.types.includes(DRAG_TYPE)) return;
    if (!canDropOn(row.node)) {
      setDrop(null);
      return;
    }
    event.preventDefault();
    event.dataTransfer.dropEffect = "move";
    const rect = event.currentTarget.getBoundingClientRect();
    const y = (event.clientY - rect.top) / rect.height;
    const zone = y < 0.28 ? "before" : y > 0.72 ? "after" : "inside";
    if (drop?.id !== row.node.id || drop.zone !== zone)
      setDrop({ id: row.node.id, zone });
  };
  const endDrag = () => {
    setDragging(null);
    setDrop(null);
    setSectionDrop(undefined);
  };

  const deferred = useDeferredValue(query.trim());
  const results = useQuery({
    ...opQuery("search", { query: deferred, limit: 20 }),
    enabled: deferred.length > 0,
    placeholderData: (previous) => previous,
  }).data;

  const creatingRow = (depth: number) => (
    <NewDocInput
      depth={depth}
      onCancel={(escaped) => {
        setCreating(null);
        // Esc: back to the tree row, once the input is gone.
        if (escaped) requestAnimationFrame(() => focusRow(focused ?? current));
      }}
      onSubmit={(title) => {
        const target = creating;
        setCreating(null);
        if (target)
          void actions.create({
            title,
            parent: target.parent,
            project: target.project,
          });
      }}
    />
  );

  const renderSection = (section: Section) => {
    const sectionRows = rows.filter((row) => {
      let top = row.node;
      let parent = row.parent;
      const seen = new Set([top.id]);
      while (parent && !seen.has(parent.id)) {
        seen.add(parent.id);
        top = parent;
        parent = bySlug.get(parent.slug)?.parent;
      }
      return section.nodes.includes(top);
    });
    const key = section.project ?? "__general";
    return (
      <div key={key} className="flex flex-col gap-px">
        {/* biome-ignore lint/a11y/noStaticElementInteractions: drop zone for dragging a document to the top of a section */}
        <div
          className={cx(
            "group/section flex h-8 items-center justify-between rounded-[10px] pr-1 pl-2.5",
            sectionDrop === section.project && "bg-strom/15",
          )}
          onDragOver={(event) => {
            if (!dragging) return;
            event.preventDefault();
            setSectionDrop(section.project);
            setDrop(null);
          }}
          onDragLeave={() => setSectionDrop(undefined)}
          onDrop={(event) => {
            event.preventDefault();
            if (dragging)
              void actions.move(
                dragging,
                { kind: "section", project: section.project },
                sections,
              );
            endDrag();
          }}
        >
          <span className="truncate text-eyebrow font-semibold text-text-3">
            {section.label}
          </span>
          <button
            type="button"
            tabIndex={-1}
            aria-label={`Neues Dokument in ${section.label}`}
            onClick={() => startCreate(null, section.project)}
            className="press flex size-6 items-center justify-center rounded-control text-text-3 opacity-0 outline-none transition-opacity duration-150 group-hover/section:opacity-100 hover-fine:bg-white/[0.06] hover-fine:text-text focus-visible:opacity-100 pointer-coarse:opacity-100"
          >
            <IconPlus size={14} />
          </button>
        </div>
        {creating && !creating.parent && creating.project === section.project
          ? creatingRow(0)
          : null}
        {sectionRows.map((row, index) => {
          const { node, depth } = row;
          const active = node.slug === current;
          const expanded = node.children.length
            ? !shown.has(node.id)
            : undefined;
          const indicator = drop?.id === node.id ? drop.zone : null;
          return (
            <div key={node.id}>
              {/* biome-ignore lint/a11y/noStaticElementInteractions: drag source and drop target; the link inside is the focusable tree item */}
              <div
                className={cx(
                  rowBase,
                  active
                    ? "glass-lit text-text"
                    : "text-text-2 hover-fine:bg-fill-1 hover-fine:text-text",
                  indicator === "inside" &&
                    "bg-strom/15 shadow-[inset_0_0_0_1.5px_rgb(111_157_255/0.6)]",
                  dragging?.id === node.id && "opacity-40",
                )}
                draggable
                onDragStart={(event) => {
                  event.dataTransfer.setData(DRAG_TYPE, node.slug);
                  event.dataTransfer.effectAllowed = "move";
                  setDragging(node);
                }}
                onDragEnd={endDrag}
                onDragOver={(event) => onRowDragOver(event, row)}
                onDrop={(event) => {
                  event.preventDefault();
                  if (
                    dragging &&
                    drop &&
                    drop.id === node.id &&
                    canDropOn(node)
                  ) {
                    const target = dropTarget(row, drop.zone);
                    if (target.kind === "inside") toggle(node, true);
                    void actions.move(dragging, target, sections);
                  }
                  endDrag();
                }}
              >
                {indicator && indicator !== "inside" && (
                  <span
                    aria-hidden="true"
                    className={cx(
                      "pointer-events-none absolute right-1 h-0.5 rounded-full bg-strom",
                      indicator === "before" ? "-top-px" : "-bottom-px",
                    )}
                    style={{ left: 10 + depth * 14 }}
                  />
                )}
                {node.children.length > 0 && (
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={expanded ? "Zuklappen" : "Aufklappen"}
                    onClick={() => toggle(node)}
                    className="absolute z-[1] flex size-5 items-center justify-center rounded-[5px] text-text-3 outline-none hover-fine:bg-white/[0.08] hover-fine:text-text"
                    style={{ left: 4 + depth * 14 }}
                  >
                    <IconChevron
                      size={12}
                      className={cx(
                        "transition-transform duration-150 ease-[var(--ease-out)]",
                        expanded && "rotate-90",
                      )}
                    />
                  </button>
                )}
                <Link
                  to="/wiki/$slug"
                  params={{ slug: node.slug }}
                  role="treeitem"
                  aria-level={depth + 1}
                  aria-expanded={expanded}
                  aria-selected={active}
                  aria-posinset={index + 1}
                  aria-setsize={sectionRows.length}
                  data-slug={node.slug}
                  tabIndex={
                    node.slug === (focused ?? rows[0]?.node.slug) ? 0 : -1
                  }
                  onFocus={() => setFocused(node.slug)}
                  onClick={onNavigate}
                  draggable={false}
                  title={node.title.length > 28 ? node.title : undefined}
                  className="flex h-full min-w-0 flex-1 items-center rounded-control pr-2 outline-none group-hover/row:pr-14 group-focus-within/row:pr-14 focus-visible:outline-solid pointer-coarse:pr-16"
                  style={{ paddingLeft: 26 + depth * 14 }}
                >
                  <span className={cx("truncate", active && "font-semibold")}>
                    {node.title}
                  </span>
                </Link>
                <div className="absolute right-1 flex items-center opacity-0 transition-opacity duration-150 group-hover/row:opacity-100 group-focus-within/row:opacity-100 pointer-coarse:opacity-100">
                  <button
                    type="button"
                    tabIndex={-1}
                    aria-label={`Unterdokument in „${node.title}“`}
                    onClick={() => startCreate(node, node.project)}
                    className="press flex size-6 items-center justify-center rounded-control text-text-3 outline-none hover-fine:bg-white/[0.08] hover-fine:text-text"
                  >
                    <IconPlus size={14} />
                  </button>
                  <Menu
                    label={`Aktionen für „${node.title}“`}
                    trigger={
                      <button
                        type="button"
                        tabIndex={-1}
                        className="press flex size-6 items-center justify-center rounded-control text-text-3 outline-none hover-fine:bg-white/[0.08] hover-fine:text-text"
                      >
                        <IconMore size={14} />
                      </button>
                    }
                    items={[
                      {
                        label: "Unterdokument",
                        icon: <IconPlus size={14} />,
                        onSelect: () => startCreate(node, node.project),
                      },
                      "separator",
                      {
                        label: "Archivieren",
                        icon: <IconTrash size={14} />,
                        tone: "danger",
                        onSelect: () => void actions.archive(node, current),
                      },
                    ]}
                  />
                </div>
              </div>
              {creating?.parent?.id === node.id && creatingRow(depth + 1)}
            </div>
          );
        })}
      </div>
    );
  };

  const general = sections.some((s) => s.project === null);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-1.5 px-3 pb-3">
        <label className="well group/search flex h-9 min-w-0 flex-1 items-center gap-2 rounded-full px-3 text-text-2 transition-shadow duration-150 focus-within:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_4px_rgb(111_157_255/0.2)] pointer-coarse:h-11">
          <IconSearch size={14} className="shrink-0" />
          <input
            ref={searchRef}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                setQuery("");
                event.currentTarget.blur();
              }
            }}
            type="search"
            enterKeyHint="search"
            placeholder="Im Wiki suchen"
            aria-label="Im Wiki suchen"
            className="min-w-0 flex-1 bg-transparent text-meta text-text outline-none placeholder:text-text-3 pointer-coarse:text-base"
          />
          <Kbd shortcut="search" className="group-focus-within/search:hidden" />
        </label>
        <button
          type="button"
          aria-label="Neues Dokument"
          title="Neues Dokument (N)"
          onClick={() => {
            const doc = docs.find((d) => d.slug === current);
            startCreate(null, doc?.project ?? null);
          }}
          className="press flex size-9 shrink-0 items-center justify-center rounded-full text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid pointer-coarse:size-11"
        >
          <IconPlus />
        </button>
      </div>

      {deferred ? (
        <SearchResults
          results={results?.docs}
          query={deferred}
          current={current}
          onNavigate={() => {
            setQuery("");
            onNavigate?.();
          }}
        />
      ) : (
        <div
          ref={treeRef}
          role="tree"
          aria-label="Dokumente"
          tabIndex={-1}
          onKeyDown={onKeyDown}
          className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto overscroll-contain px-3 pb-6"
        >
          {!general &&
            creating &&
            !creating.parent &&
            creating.project === null && (
              <div className="flex flex-col gap-px">{creatingRow(0)}</div>
            )}
          {sections.map(renderSection)}
          {sections.length === 0 && !creating && (
            <p className="px-2.5 pt-2 text-meta text-text-3">
              Noch keine Dokumente.
            </p>
          )}
          <MemoryViewLinks />
        </div>
      )}
    </div>
  );
}

function NewDocInput({
  depth,
  onSubmit,
  onCancel,
}: {
  depth: number;
  onSubmit: (title: string) => void;
  onCancel: (escaped?: boolean) => void;
}) {
  const [title, setTitle] = useState("");
  return (
    <div className={cx(rowBase, "bg-fill-2")}>
      <span
        aria-hidden="true"
        className="absolute flex size-5 items-center justify-center text-text-3"
        style={{ left: 4 + depth * 14 }}
      >
        <IconWiki size={12} />
      </span>
      <input
        // biome-ignore lint/a11y/noAutofocus: the user just asked for a new document
        autoFocus
        value={title}
        onChange={(event) => setTitle(event.target.value)}
        onBlur={() => (title.trim() ? onSubmit(title.trim()) : onCancel())}
        onKeyDown={(event) => {
          event.stopPropagation();
          if (event.key === "Enter" && title.trim()) {
            event.preventDefault();
            onSubmit(title.trim());
          }
          if (event.key === "Escape") onCancel(true);
        }}
        placeholder="Titel"
        aria-label="Titel des neuen Dokuments"
        enterKeyHint="done"
        className="h-full min-w-0 flex-1 bg-transparent pr-2 text-meta text-text outline-none placeholder:text-text-3 pointer-coarse:text-base"
        style={{ paddingLeft: 26 + depth * 14 }}
      />
    </div>
  );
}

function SearchResults({
  results,
  query,
  current,
  onNavigate,
}: {
  results?: { slug: string; title: string }[];
  query: string;
  current?: string;
  onNavigate?: () => void;
}): ReactNode {
  if (!results) return <div className="flex-1" />;
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-px overflow-y-auto px-3 pb-6">
      <p className="px-2.5 pb-1 text-eyebrow font-semibold text-text-3">
        Treffer
      </p>
      {results.length === 0 && (
        <p className="px-2.5 pt-1 text-meta text-text-3">
          Nichts gefunden für „{query}“.
        </p>
      )}
      {results.map((doc) => (
        <Link
          key={doc.slug}
          to="/wiki/$slug"
          params={{ slug: doc.slug }}
          onClick={onNavigate}
          className={cx(
            rowBase,
            "px-2.5 focus-visible:outline-solid",
            doc.slug === current
              ? "glass-lit text-text"
              : "text-text-2 hover-fine:bg-fill-1 hover-fine:text-text",
          )}
        >
          <IconWiki size={14} className="mr-2 shrink-0 text-text-3" />
          <span className="truncate">{doc.title}</span>
        </Link>
      ))}
    </div>
  );
}
