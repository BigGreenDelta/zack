import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useRef, useState } from "react";
import { useRights } from "../groups/rights";
import { VisibleTo } from "../groups/VisibleTo";
import { useT } from "../i18n";
import { useFocusBack } from "../lib/draft";
import { inputLimit } from "../lib/limits";
import { useAreaOn } from "../shell/areas";
import { useMe } from "../shell/data";
import { PageHeader } from "../shell/PageHeader";
import { tierHintKey } from "../shell/terms";
import { areaViews, type ProjectView } from "../shell/views";
import { sideKey, tierKey } from "../tasks/labels";
import type { Project } from "../tasks/model";
import { showsSides } from "../tasks/model";
import { Bead } from "../ui/Bead";
import { cx } from "../ui/cx";
import { FieldMessage, Textarea } from "../ui/Input";
import {
  IconCheck,
  IconChevron,
  IconClock,
  IconPencil,
  IconWiki,
} from "../ui/icons";
import { Menu, type MenuEntry } from "../ui/Menu";
import { MetaLine, metaLink } from "../ui/MetaLine";
import type { PageTab } from "../ui/PageTabs";
import { Tooltip } from "../ui/Tooltip";
import { ViewSwitcher } from "../ui/ViewSwitcher";
import { docsQuery } from "../wiki/actions";
import { useProjectActions } from "./data";
import { ProjectTimeDialog } from "./ProjectGlance";
import { HealthDot, healthKey, ProjectHealthPicker } from "./ProjectHealth";
import { ProjectSettings } from "./ProjectSettings";
import { StandText, useStandDraft } from "./Stand";

/**
 * "Stand": the short, current state every agent reads before working, as one
 * quiet strip on the project page: the text (two lines at most), who wrote
 * it and how old it is. Click it to write; Enter saves, Shift+Enter starts a
 * new line, Esc leaves it as it was. Old text fades and says how old it is.
 */
export function StandCard({ project }: { project: Project }) {
  const t = useT();
  const me = useMe();
  const stand = useStandDraft(project);
  const editing = stand.draft !== null;
  const trigger = useRef<HTMLButtonElement>(null);
  useFocusBack(editing, trigger);
  if (!useRights().mayEdit(project.slug))
    return project.statusText ? (
      <section
        aria-label={t("webProjects.statusLabel")}
        className="glass-tile flex min-h-12 items-start rounded-card px-4 py-3"
      >
        <StandText project={project} age="beside" />
      </section>
    ) : null;

  return (
    <section
      aria-label={t("webProjects.statusLabel")}
      className="glass-tile rounded-card"
    >
      {editing ? (
        <div className="p-2">
          <Textarea
            autoFocus
            value={stand.draft ?? ""}
            maxLength={inputLimit("status", me.kind)}
            aria-label={t("webProjects.statusAria")}
            aria-invalid={stand.error ? true : undefined}
            aria-busy={stand.saving || undefined}
            placeholder={t("webProjects.statusPlaceholderLong")}
            onChange={(event) => stand.change(event.target.value)}
            onFocus={(event) =>
              event.currentTarget.setSelectionRange(
                event.currentTarget.value.length,
                event.currentTarget.value.length,
              )
            }
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                stand.submit();
              }
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                stand.cancel();
              }
            }}
            onBlur={stand.submit}
            className="min-h-[44px] text-body"
          />
          <FieldMessage>{stand.error}</FieldMessage>
        </div>
      ) : (
        <button
          ref={trigger}
          type="button"
          onClick={() => stand.open(project.statusText ?? "")}
          data-own-enter
          title={t("webProjects.writeStatus")}
          className="press flex min-h-12 w-full items-start rounded-card px-4 py-3 text-left outline-none focus-visible:outline-solid pointer-coarse:min-h-14"
        >
          {project.statusText && project.statusAt ? (
            <StandText project={project} age="beside" />
          ) : (
            <span className="text-body text-text-3">
              {t("webProjects.writeStatusEllipsis")}
            </span>
          )}
        </button>
      )}
    </section>
  );
}

/**
 * The project page's header: the same PageHeader as every destination, so
 * the title never moves. The path and the open count sit in the meta line;
 * focus and settings at the top right.
 */
export function ProjectHeader({
  project,
  parent,
  open,
  hue,
  views,
}: {
  project: Project;
  parent?: Project;
  open: number;
  /** The project's bead hue. */
  hue?: string;
  /** The page's views: tabs, the open one, and how to change it. */
  views: {
    describe: (view: ProjectView) => Omit<PageTab<ProjectView>, "id">;
    value: ProjectView;
    onChange: (view: ProjectView) => void;
  };
}) {
  const t = useT();
  const [editing, setEditing] = useState(false);
  const [timing, setTiming] = useState(false);
  const actions = useProjectActions();
  const { mayEdit, mayAdmin } = useRights();
  // Everything that is not tasks or timeline sits in one menu at the end of
  // the tabs: the graph, the focus of a product, the settings.
  const menu: MenuEntry[] = !mayAdmin(project)
    ? []
    : [
        ...(showsSides(project)
          ? (["sales", "produkt"] as const).map((side) => ({
              label: t("webProjects.focusOn", { side: t(sideKey[side]) }),
              icon:
                project.focus === side ? <IconCheck size={14} /> : undefined,
              onSelect: () =>
                void actions.setFocus(
                  project,
                  project.focus === side ? null : side,
                ),
            }))
          : []),
        ...(showsSides(project) ? (["separator"] as const) : []),
        {
          label: t("webProjects.edit"),
          icon: <IconPencil size={14} />,
          onSelect: () => setEditing(true),
        },
        {
          label: t("webProjects.timeAndBilling"),
          icon: <IconClock size={14} />,
          onSelect: () => setTiming(true),
        },
      ];
  return (
    <>
      <PageHeader
        title={project.name}
        meta={
          <MetaLine>
            <>
              <Bead hue={hue} size={10} className="mr-0.5" />
              <Tooltip content={t(tierHintKey[project.tier])}>
                <Link to="/projekte" data-own-enter className={metaLink}>
                  {t(tierKey[project.tier])}
                </Link>
              </Tooltip>
              {parent && (
                <>
                  <IconChevron size={12} className="shrink-0 text-text-3" />
                  <Link
                    to="/projekte/$slug"
                    params={{ slug: parent.slug }}
                    data-own-enter
                    className={cx(metaLink, "truncate")}
                  >
                    {parent.name}
                  </Link>
                </>
              )}
            </>
            <span className="tabular whitespace-nowrap">
              {open === 0
                ? t("webProjects.noneOpen")
                : t("webProjects.openCount", { count: open })}
            </span>
            {mayEdit(project.slug) ? (
              <ProjectHealthPicker project={project} />
            ) : (
              <span className="flex items-center gap-1.5 whitespace-nowrap">
                <HealthDot health={project.health} />
                {t(healthKey[project.health])}
              </span>
            )}
            <ProjectDocs project={project} />
            <VisibleTo project={project} />
          </MetaLine>
        }
        tabs={
          <ViewSwitcher
            label={t("webUi.view")}
            views={areaViews.projekt}
            describe={views.describe}
            value={views.value}
            onChange={views.onChange}
            moreLabel={null}
            extraItems={menu}
          />
        }
      />
      <ProjectSettings
        project={project}
        open={editing}
        onOpenChange={setEditing}
      />
      <ProjectTimeDialog
        project={project}
        open={timing}
        onOpenChange={setTiming}
      />
    </>
  );
}

/** The project's wiki documents, one click from its page. */
function ProjectDocs({ project }: { project: Project }) {
  const t = useT();
  const navigate = useNavigate();
  const wiki = useAreaOn("wiki");
  const docs = (useQuery({ ...docsQuery, enabled: wiki }).data ?? []).filter(
    (doc) => doc.project === project.slug && !doc.archivedAt,
  );
  if (!wiki || docs.length === 0) return null;
  const [first] = docs;
  return docs.length === 1 && first ? (
    <Link
      to="/wiki/$slug"
      params={{ slug: first.slug }}
      data-own-enter
      className={cx(metaLink, "flex items-center gap-1.5")}
    >
      <IconWiki size={14} className="shrink-0" />
      <span className="sr-only">{t("webProjects.documentPrefix")}</span>
      <span className="max-w-[36ch] truncate">{first.title}</span>
    </Link>
  ) : (
    <Menu
      align="start"
      label={t("webProjects.documentsFor", { name: project.name })}
      trigger={
        <button
          type="button"
          data-own-enter
          className={cx(metaLink, "tabular flex items-center gap-1.5")}
        >
          <IconWiki size={14} className="shrink-0" />
          {t("webProjects.documentsCount", { count: docs.length })}
        </button>
      }
      items={[
        ...docs.slice(0, 30).map((doc) => ({
          label: doc.title,
          onSelect: () =>
            void navigate({ to: "/wiki/$slug", params: { slug: doc.slug } }),
        })),
        ...(docs.length > 30
          ? [
              {
                label: t("webWiki.allProjectPages", { count: docs.length }),
                onSelect: () => void navigate({ to: "/wiki" }),
              },
            ]
          : []),
      ]}
    />
  );
}
