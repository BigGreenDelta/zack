import { useQuery } from "@tanstack/react-query";
import { Link, useLocation, useNavigate } from "@tanstack/react-router";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useLanguage, useT } from "../i18n";
import { buildLabel } from "../lib/build-info";
import {
  desktopDownloadLabel,
  getDesktopRelease,
  useDesktopPlatform,
} from "../lib/desktop-release";
import { useSignOut } from "../lib/sign-out";
import { openSettings } from "../settings/SettingsDialog";
import { copyVersion } from "../settings/VersionLine";
import { changeView, useView } from "../settings/view";
import { toggleViewPanel } from "../settings/view-panel";
import { usePlaceVisible } from "../shell/areas";
import { shellQueries, useInboxCount, useMe, useProjects } from "../shell/data";
import { useNewTask } from "../shell/new-task";
import { useShell } from "../shell/shell-state";
import { useDayShown, useNavTarget } from "../shell/start";
import { useExpiryText } from "../tasks/expiry";
import { tierKey } from "../tasks/labels";
import { type Project, showsSides, tiers } from "../tasks/model";
import {
  dropClass,
  type TaskDrop,
  useDragAutoScroll,
  useTaskDrop,
} from "../tasks/task-drag";
import { ActorName, Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { CountBadge, countInRow } from "../ui/CountBadge";
import { cx } from "../ui/cx";
import {
  IconChevron,
  IconCopy,
  IconDownload,
  IconKeyboard,
  IconLogout,
  IconMore,
  IconPlus,
  IconSearch,
  IconSettings,
  IconSidebar,
  IconView,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { Menu } from "../ui/Menu";
import { Tooltip } from "../ui/Tooltip";
import { Wordmark } from "../ui/Wordmark";
import { inRail, navGroups, type RailItem, railPlace } from "./nav";
import { RailTimer as ShellTimer } from "./RailTimer";
import { tiersScript, useClosedTiers } from "./rail-tiers";

const noChange = () => () => {};

/** A destination. The current one is a lit strip of glass. */
const itemClass =
  "group/item relative flex h-8 shrink-0 items-center short:h-7 gap-[11px] rounded-[10px] px-2.5 text-[14.5px] font-medium text-contrast/90 outline-none transition-[background-color,color] duration-150 ease-out hover-fine:bg-fill-2 hover-fine:text-contrast active:bg-fill-1 active:duration-0 focus-visible:outline-solid data-[status=active]:text-contrast data-[status=active]:glass-lit rail-collapsed:w-10 rail-collapsed:justify-center rail-collapsed:px-0 pointer-coarse:h-11 pointer-coarse:text-lede";

/** Destinations a task can be dropped on: the same as P, B and the pinboard. */
const taskDrops: Partial<Record<RailItem["to"], TaskDrop>> = {
  "/": { kind: "today" },
  "/backlog": { kind: "backlog" },
  "/pinnwand": { kind: "pinboard" },
};

function NavLink({ item, count }: { item: RailItem; count?: number }) {
  const t = useT();
  const expiryText = useExpiryText();
  const Icon = item.icon;
  const drop = useTaskDrop<HTMLAnchorElement>(taskDrops[item.to] ?? null);
  // Backlog lives under Heute, Agents and Verlauf under Team: there the
  // place they belong to stays lit.
  const lit = useLocation({
    select: (location) =>
      item.to !== "/projekte" &&
      location.pathname !== item.to &&
      railPlace(location.pathname) === item.to,
  });
  const inProject = useLocation({
    select: (location) =>
      item.to === "/projekte" && location.pathname.startsWith("/projekte/"),
  });
  // `/` is my day or everybody's tasks: the entry of what is shown is lit.
  const day = useDayShown();
  const home = useLocation({ select: (location) => location.pathname === "/" });
  const shown = home && item.to === (day ? "/" : "/alle");
  const link = (
    <Link
      ref={drop.ref}
      {...useNavTarget()(item)}
      // An open project is lit itself, in the list below; the narrow rail has
      // no list, so there its place is.
      activeOptions={{ exact: item.to === "/" || item.to === "/projekte" }}
      aria-current={lit || shown ? "page" : undefined}
      className={cx(
        itemClass,
        (lit || shown) && "glass-lit text-contrast",
        inProject && "rail-collapsed:glass-lit rail-collapsed:text-contrast",
        dropClass[drop.phase],
      )}
    >
      <Icon
        size={17}
        className="shrink-0 opacity-85 group-data-[status=active]/item:opacity-100"
      />
      <span className="flex-1 truncate rail-collapsed:sr-only">
        {t(item.label)}
      </span>
      <CountBadge
        count={count ?? 0}
        className={cx(
          countInRow,
          "rail-collapsed:absolute rail-collapsed:-top-0.5 rail-collapsed:-right-0.5 rail-collapsed:h-4 rail-collapsed:min-w-4 rail-collapsed:px-1 rail-collapsed:text-[10px]",
        )}
      />
    </Link>
  );
  return (
    <Tooltip
      content={
        item.hint ? (
          <span className="flex flex-col gap-0.5">
            <span className="font-semibold">{t(item.label)}</span>
            <span className="font-normal text-text-2">
              {expiryText(item.hint)}
            </span>
          </span>
        ) : (
          t(item.label)
        )
      }
      shortcut={item.shortcut}
      side="right"
    >
      {link}
    </Tooltip>
  );
}

function ProjectLink({
  project,
  parent,
}: {
  project: Project;
  parent?: Project;
}) {
  const t = useT();
  const { hue } = useProjects();
  const focus =
    showsSides(project) && project.focus === "sales"
      ? t("labels.sideSales")
      : null;
  const drop = useTaskDrop<HTMLAnchorElement>({
    kind: "project",
    slug: project.slug,
    name: project.name,
  });
  return (
    <Link
      ref={drop.ref}
      to="/projekte/$slug"
      params={{ slug: project.slug }}
      className={cx(
        itemClass,
        dropClass[drop.phase],
        parent
          ? "h-7 gap-2.5 pl-[30px] text-[14px] font-normal text-contrast/80"
          : "h-[30px] gap-3 pl-3.5",
      )}
      title={focus ? `Fokus: ${focus}` : undefined}
    >
      <Bead
        hue={hue(project.slug)}
        size={parent ? 7 : undefined}
        className="mx-px"
      />
      <span className="flex-1 truncate">{project.name}</span>
      {focus && (
        <span className="shrink-0 text-[11.5px] font-semibold text-text-2 group-data-[status=active]/item:text-contrast">
          {focus}
        </span>
      )}
    </Link>
  );
}

/**
 * The projects that were there when the rail first had them. A project
 * created or restored later rises into place, so you see where it went.
 */
function useKnownProjects() {
  const { data } = useQuery(shellQueries.projects);
  const [known, setKnown] = useState(() =>
    data ? new Set(data.map((p) => p.slug)) : null,
  );
  useEffect(() => {
    if (data && !known) setKnown(new Set(data.map((p) => p.slug)));
  }, [data, known]);
  return (slug: string) => known !== null && !known.has(slug);
}

/**
 * The projects under the "Projekte" entry, by area. It scrolls inside its
 * own bounded region, so the destinations below never leave the screen, and
 * each area folds (remembered per person, see `rail-tiers`). It keeps room
 * for about six projects (they are drop targets for tasks); below that the
 * whole list scrolls instead. It scrolls by itself while a task is held at
 * its edge.
 */
function ProjectTree({ inDrawer }: { inDrawer: boolean }) {
  const t = useT();
  const { tree } = useProjects();
  const me = useMe();
  const arrived = useKnownProjects();
  const { closed, toggle } = useClosedTiers(me.id);
  // The server's first paint needs the script. Mounted later (a switch to
  // Classic, the phone's sheet) React would refuse it, and nothing is needed.
  const firstPaint = useSyncExternalStore(
    noChange,
    () => false,
    () => true,
  );
  const more = useMoreBelow(keepRoom);
  useDragAutoScroll(more.ref);
  return (
    <div
      ref={more.ref}
      data-more={more.below || undefined}
      className="no-scrollbar flex min-h-0 flex-col overflow-y-auto overscroll-contain pb-1 pl-3 [--fade:32px] data-more:fade-bottom rail-collapsed:hidden"
    >
      {firstPaint && !inDrawer && (
        // biome-ignore lint/security/noDangerouslySetInnerHtml: inline script; the only value is the actor id, JSON-encoded
        <script dangerouslySetInnerHTML={{ __html: tiersScript(me.id) }} />
      )}
      {tiers.map((tier) => {
        const roots = tree(tier);
        if (!roots.length) return null;
        const open = !closed.includes(tier);
        return (
          <section key={tier} aria-label={t(tierKey[tier])}>
            <h3 className="mt-1.5 short:mt-0.5">
              <button
                type="button"
                data-tier-toggle={tier}
                aria-expanded={open}
                onClick={() => toggle(tier)}
                className="flex h-6 w-full items-center gap-1 rounded-[8px] short:h-5 px-2.5 text-left text-[12px] font-medium text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid pointer-coarse:h-10"
              >
                <IconChevron
                  size={11}
                  className="-ml-1 shrink-0 rotate-90 transition-[rotate] duration-150"
                />
                {t(tierKey[tier])}
              </button>
            </h3>
            <ul data-tier-list={tier} className="flex flex-col">
              {roots.map((project) => (
                // Keyed by slug: the optimistic row and the saved one are the
                // same row, so it rises in once.
                <li
                  key={project.slug}
                  className={cx(arrived(project.slug) && "rise-in")}
                >
                  <ProjectLink project={project} />
                  {project.children.length > 0 && (
                    <ul className="flex flex-col">
                      {project.children.map((child) => (
                        <li
                          key={child.slug}
                          className={cx(arrived(child.slug) && "rise-in")}
                        >
                          <ProjectLink project={child} parent={project} />
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              ))}
            </ul>
          </section>
        );
      })}
    </div>
  );
}

function CurrentUser() {
  const t = useT();
  const me = useMe();
  const signOut = useSignOut();
  const navigate = useNavigate();
  const { setHelpOpen } = useShell();
  const [menuOpen, setMenuOpen] = useState(false);
  const platform = useDesktopPlatform();
  const { data: release } = useQuery({
    queryKey: ["desktop-release"],
    queryFn: () => getDesktopRelease(),
    enabled: menuOpen && platform !== null,
  });
  const language = useLanguage();
  const version = platform ? release?.platforms[platform]?.version : undefined;
  return (
    <Menu
      align="start"
      label={t("shell.account")}
      onOpenChange={setMenuOpen}
      trigger={
        <button
          type="button"
          className="flex w-full items-center gap-2.5 rounded-control p-1.5 short:py-1 text-left outline-none transition-colors duration-150 hover-fine:bg-fill-1 focus-visible:outline-solid data-[popup-open]:bg-fill-2 rail-collapsed:justify-center rail-collapsed:px-0"
        >
          <Avatar actor={me} me size="md" />
          <span className="min-w-0 flex-1 truncate text-[14.5px] font-medium text-text rail-collapsed:sr-only">
            <ActorName actor={me} />
          </span>
        </button>
      }
      items={[
        {
          id: "desktop-download",
          label: desktopDownloadLabel(version, language),
          icon: <IconDownload />,
          onSelect: () => void navigate({ to: "/desktop-app" }),
        },
        {
          label: t("shell.settings"),
          icon: <IconSettings />,
          onSelect: openSettings,
        },
        {
          label: t("shell.shortcuts"),
          icon: <IconKeyboard />,
          shortcut: "help",
          onSelect: () => setHelpOpen(true),
        },
        "separator",
        {
          label: t("shell.signOut"),
          icon: <IconLogout />,
          onSelect: signOut,
        },
        "separator",
        {
          label: `Zack ${buildLabel}`,
          icon: <IconCopy />,
          onSelect: () => void copyVersion(t),
        },
      ]}
    />
  );
}

/**
 * "Neue Aufgabe" on a wide screen: always here, at the foot of the rail,
 * outside the scrolling list, so it never covers a row (on a phone it is the
 * orb beside the dock). The composer opens at the bottom of the work surface.
 */
function RailNewTask() {
  const t = useT();
  const newTask = useNewTask();
  return (
    <Tooltip content={t("shell.newTask")} shortcut="newTask" side="right">
      <button
        type="button"
        data-sound="press"
        onClick={newTask}
        aria-label={t("shell.newTask")}
        className="press group mt-2 flex h-[46px] short:h-10 w-full shrink-0 items-center gap-2.5 rounded-full bg-control pr-3 pl-[5px] text-left shadow-[var(--specular),inset_0_0_0_1px_var(--color-line)] outline-none transition-[background-color] duration-150 hover-fine:bg-control-hover focus-visible:outline-solid rail-collapsed:size-[46px] rail-collapsed:justify-center rail-collapsed:px-0"
      >
        <span className="chrome-orb grid size-9 shrink-0 place-items-center rounded-full transition-[filter] duration-150 group-hover:brightness-[1.08]">
          <IconPlus size={17} strokeWidth={1.8} />
        </span>
        <span className="flex-1 truncate text-[14.5px] font-medium text-contrast/90 rail-collapsed:sr-only">
          {t("shell.newTask")}
        </span>
        <Kbd shortcut="newTask" className="rail-collapsed:hidden" />
      </button>
    </Tooltip>
  );
}

/**
 * The quiet "Mehr" at the foot of the rail. Expanded, it holds the places
 * kept out of the list (Ideen, Asse, Schlüssel, only those switched on) and
 * a jump to Agents. Collapsed, the rail keeps five icons (`compact` in
 * `nav.ts`) and every other place is one tap away here.
 */
function RailMore({ collapsed }: { collapsed: boolean }) {
  const t = useT();
  const visible = usePlaceVisible();
  const navigate = useNavigate();
  const target = useNavTarget();
  const path = useLocation({ select: (location) => location.pathname });
  const rest = navGroups
    .flatMap((group) => group.items)
    .filter(
      (item) =>
        visible(item.to) &&
        (item.secondary ||
          (collapsed ? inRail(item) && !item.compact : item.to === "/agents")),
    )
    // Agents last: a jump into Team, not a place of its own.
    .sort((a, b) => Number(a.to === "/agents") - Number(b.to === "/agents"));
  if (!rest.length) return null;
  const current = rest.some(
    (item) => item.secondary && railPlace(path) === item.to,
  );
  const items = rest.map((item) => ({
    id: item.to,
    label: t(item.label),
    icon: <item.icon size={15} />,
    shortcut: item.shortcut,
    onSelect: () => void navigate(target(item)),
  }));
  return (
    <Menu
      align="start"
      label={t("shell.more")}
      items={items}
      trigger={
        <button
          type="button"
          aria-label={collapsed ? t("shell.more") : undefined}
          className={cx(
            itemClass,
            "w-full text-left text-text-2 data-[popup-open]:bg-fill-2 data-[popup-open]:text-contrast",
            current && "glass-lit text-contrast",
          )}
        >
          <IconMore size={17} className="shrink-0 opacity-85" />
          {!collapsed && (
            <span className="flex-1 truncate">{t("shell.more")}</span>
          )}
        </button>
      }
    />
  );
}

/** "Ansicht anpassen", beside the account. */
function RailView() {
  const t = useT();
  return (
    <Tooltip content={t("view.title")} shortcut="view" side="right">
      <button
        type="button"
        data-view-button
        onClick={() => toggleViewPanel()}
        aria-label={t("view.title")}
        className="press flex size-8 shrink-0 items-center justify-center rounded-[10px] text-text-2 outline-none transition-[background-color,color] duration-150 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid pointer-coarse:size-11"
      >
        <IconView size={17} />
      </button>
    </Tooltip>
  );
}

/** Settings, one quiet icon beside the account. */
function RailSettings() {
  const t = useT();
  return (
    <Tooltip content={t("shell.settings")} side="right">
      <button
        type="button"
        onClick={openSettings}
        aria-label={t("shell.settings")}
        className="press flex size-8 shrink-0 items-center justify-center rounded-[10px] text-text-2 outline-none transition-[background-color,color] duration-150 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid pointer-coarse:size-11 rail-collapsed:hidden"
      >
        <IconSettings size={17} />
      </button>
    </Tooltip>
  );
}

/** Room for about six projects: the tree's group never shrinks below it. */
const TREE_ROOM = 236;
function keepRoom(tree: HTMLElement) {
  const group = tree.closest("section");
  if (!group) return;
  // A hidden tree (the collapsed rail) needs no room.
  if (!tree.getClientRects().length) {
    group.style.minHeight = "";
    return;
  }
  // The group's own content without the tree, not its height: that is held
  // up by the minimum set here before, also after tiers were closed.
  const box = getComputedStyle(group);
  let rest =
    Number.parseFloat(box.paddingTop) +
    Number.parseFloat(box.paddingBottom) +
    Number.parseFloat(box.borderTopWidth) +
    Number.parseFloat(box.borderBottomWidth) -
    tree.offsetHeight;
  for (const child of group.children) {
    const margin = getComputedStyle(child);
    rest +=
      child.getBoundingClientRect().height +
      Number.parseFloat(margin.marginTop) +
      Number.parseFloat(margin.marginBottom);
  }
  group.style.minHeight = `${rest + Math.min(tree.scrollHeight, TREE_ROOM)}px`;
}

/**
 * Whether a scroll area hides content below its bottom edge. The rail hides
 * its scrollbar, so a fade says that Wiki and Team are further down
 * when the project tree pushes them out of view.
 */
function useMoreBelow(onMeasure?: (element: HTMLElement) => void) {
  const ref = useRef<HTMLDivElement>(null);
  const [below, setBelow] = useState(false);
  const measured = useRef(onMeasure);
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    const measure = () => {
      measured.current?.(element);
      setBelow(
        element.scrollHeight - element.scrollTop - element.clientHeight > 4,
      );
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    for (const child of element.children) observer.observe(child);
    element.addEventListener("scroll", measure, { passive: true });
    return () => {
      observer.disconnect();
      element.removeEventListener("scroll", measure);
    };
  }, []);
  return { ref, below };
}

/** Classic's left rail: wordmark, search, destinations, projects by tier, current user. */
export function Rail({
  inDrawer = false,
  onTimer,
}: {
  inDrawer?: boolean;
  onTimer?: () => void;
}) {
  const visible = usePlaceVisible();
  const t = useT();
  const { setPaletteOpen } = useShell();
  const inbox = useInboxCount();
  const { slim } = useView();
  const list = useMoreBelow();
  useDragAutoScroll(list.ref);
  return (
    <nav
      aria-label={t("shell.mainNavigation")}
      data-rail-expanded={inDrawer ? "" : undefined}
      className={cx(
        "flex flex-col px-3 pb-3",
        inDrawer
          ? "pt-1"
          : "h-full w-[240px] pt-3.5 short:pt-1.5 rail-collapsed:w-16 rail-collapsed:items-center rail-collapsed:px-2",
      )}
    >
      {!inDrawer && (
        <div className="flex items-center justify-between px-1.5 pt-3 pb-4 short:pb-2.5 rail-collapsed:flex-col rail-collapsed:gap-3 rail-collapsed:px-0 rail-collapsed:pt-1">
          <Link
            to="/"
            aria-label={t("shell.homeLabel")}
            className="rounded-[6px] outline-none focus-visible:outline-solid"
          >
            <Wordmark height={28} className="rail-collapsed:hidden" />
            <Wordmark
              mark
              height={24}
              className="hidden rail-collapsed:block"
            />
          </Link>
          <Tooltip content={t("shell.sidebar")} shortcut="rail" side="right">
            <button
              type="button"
              onClick={() => changeView({ slim: !slim })}
              aria-label={t("shell.sidebarToggle")}
              className="press flex size-8 items-center justify-center rounded-[10px] text-text-2 outline-none transition-[background-color,color,transform] duration-150 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid pointer-coarse:size-11"
            >
              <IconSidebar />
            </button>
          </Tooltip>
        </div>
      )}

      <button
        type="button"
        onClick={() => setPaletteOpen(true)}
        aria-label={t("shell.searchAndCommands")}
        className="well mb-3 flex h-[34px] short:mb-2 short:h-8 w-full shrink-0 items-center gap-2.5 rounded-[11px] pr-2 pl-2.5 text-left text-[14.5px] text-text-2 outline-none transition-[background-color,color] duration-150 hover-fine:bg-well-focus hover-fine:text-text focus-visible:outline-solid rail-collapsed:size-10 rail-collapsed:justify-center rail-collapsed:px-0 pointer-coarse:h-11 pointer-coarse:text-lede"
      >
        <IconSearch size={17} className="shrink-0" />
        <span className="flex-1 rail-collapsed:sr-only">
          {t("shell.search")}
        </span>
        <Kbd shortcut="palette" className="rail-collapsed:hidden" />
      </button>

      {/* Only the project tree shrinks and scrolls, down to about six
          projects. The whole list scrolls (and fades) only if even that is
          not enough. */}
      <div
        ref={list.ref}
        data-more={(!inDrawer && list.below) || undefined}
        className={cx(
          "-mx-3 flex flex-col px-3 [--fade:32px] data-more:fade-bottom rail-collapsed:-mx-2 rail-collapsed:items-center rail-collapsed:px-2",
          !inDrawer && "no-scrollbar min-h-0 flex-1 overflow-y-auto",
        )}
      >
        {navGroups.map((group, index) => (
          <section
            key={group.label ?? group.items[0]?.to}
            hidden={
              !group.items.some((item) => inRail(item) && visible(item.to))
            }
            aria-label={group.label && t(group.label)}
            className={cx(
              "flex flex-col",
              group.items.some((item) => item.tree)
                ? "min-h-[min(150px,100%)] shrink rail-collapsed:min-h-0"
                : "shrink-0",
              // The workspace group sits at the foot, under one hairline.
              group.footer
                ? cx(
                    "border-t border-line pt-2 short:pt-1.5 rail-collapsed:hidden",
                    inDrawer ? "mt-4" : "mt-auto",
                  )
                : index > 0 &&
                    "mt-4 short:mt-1.5 short:border-t short:border-line short:pt-1.5 rail-collapsed:mt-3 rail-collapsed:border-t rail-collapsed:border-line rail-collapsed:pt-3",
            )}
          >
            {group.label && (
              <h2 className="mx-2.5 mb-1 shrink-0 text-eyebrow font-medium text-text-3 short:sr-only rail-collapsed:sr-only">
                {t(group.label)}
              </h2>
            )}
            <ul className="flex min-h-0 flex-col rail-collapsed:items-center">
              {group.items
                .filter((item) => inRail(item) && visible(item.to))
                .map((item) => (
                  <li
                    key={item.to}
                    className={cx(
                      "relative",
                      item.tree ? "flex min-h-0 flex-col" : "shrink-0",
                      // Collapsed, the rail keeps the five daily places; the rest is under "Mehr".
                      !item.compact && "rail-collapsed:hidden",
                    )}
                  >
                    <NavLink
                      item={item}
                      count={item.to === "/inbox" ? inbox : undefined}
                    />
                    {item.tree && <ProjectTree inDrawer={inDrawer} />}
                  </li>
                ))}
              {group.footer && (
                <li className="shrink-0 rail-collapsed:hidden">
                  <RailMore collapsed={false} />
                </li>
              )}
            </ul>
          </section>
        ))}
        {!inDrawer && (
          <div className="mt-auto hidden shrink-0 border-t border-line pt-3 rail-collapsed:flex">
            <RailMore collapsed />
          </div>
        )}
      </div>

      <div className="mt-2 rail-collapsed:hidden">
        <ShellTimer onStart={onTimer} />
      </div>
      {!inDrawer && (
        <div className="mt-2 hidden rail-collapsed:flex rail-collapsed:justify-center">
          <ShellTimer collapsed />
        </div>
      )}
      {!inDrawer && <RailNewTask />}
      <div
        className={cx(
          "flex items-center rail-collapsed:flex-col rail-collapsed:gap-1",
          inDrawer ? "mt-3" : "mt-2",
        )}
      >
        <div className="min-w-0 flex-1 rail-collapsed:flex-none">
          <CurrentUser />
        </div>
        {!inDrawer && <RailView />}
        <RailSettings />
      </div>
    </nav>
  );
}
