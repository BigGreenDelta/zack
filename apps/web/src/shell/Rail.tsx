import { Link, useNavigate } from "@tanstack/react-router";
import { useSignOut } from "../lib/auth-client";
import { openSettings } from "../settings/Settings";
import { type Project, tierLabel, tiers } from "../tasks/model";
import { ActorName, Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import {
  IconKeyboard,
  IconLogout,
  IconPlus,
  IconSearch,
  IconSettings,
  IconSidebar,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { Menu } from "../ui/Menu";
import { MetalFill } from "../ui/Metal";
import { Tooltip } from "../ui/Tooltip";
import { useInboxCount, useMe, useProjects } from "./data";
import { type NavItem, primaryNav, projectsNav, secondaryNav } from "./nav";
import { useShell } from "./shell-state";

export function toggleRail() {
  const root = document.documentElement;
  const collapsed = root.dataset.rail !== "collapsed";
  if (collapsed) root.dataset.rail = "collapsed";
  else delete root.dataset.rail;
  try {
    localStorage.setItem("zack.rail", collapsed ? "collapsed" : "expanded");
  } catch {
    // Storage can be unavailable (private mode); the toggle still works.
  }
}

const itemClass =
  "group/item press flex h-8 items-center gap-2.5 rounded-control px-2.5 text-meta font-medium text-text-2 outline-none transition-colors duration-150 hover-fine:bg-white/[0.05] hover-fine:text-text focus-visible:ring-2 focus-visible:ring-chrome/50 data-[status=active]:bg-white/[0.07] data-[status=active]:text-text rail-collapsed:w-9 rail-collapsed:justify-center rail-collapsed:px-0";

function NavLink({ item, count }: { item: NavItem; count?: number }) {
  const Icon = item.icon;
  const link = (
    <Link
      to={item.to}
      activeOptions={{ exact: item.to === "/" }}
      className={itemClass}
    >
      <Icon className="shrink-0" />
      <span className="flex-1 truncate rail-collapsed:sr-only">
        {item.label}
      </span>
      {count ? (
        <span className="tabular flex h-[18px] min-w-[18px] items-center justify-center rounded-full bg-white/[0.09] px-1.5 text-[11px] text-text rail-collapsed:absolute rail-collapsed:mt-[-18px] rail-collapsed:ml-[18px] rail-collapsed:h-4 rail-collapsed:min-w-4 rail-collapsed:px-1 rail-collapsed:text-[10px]">
          {count}
          <span className="sr-only"> ungelesen</span>
        </span>
      ) : null}
    </Link>
  );
  return (
    <Tooltip content={item.label} shortcut={item.shortcut} side="right">
      {link}
    </Tooltip>
  );
}

function ProjectDot({ project }: { project: Project }) {
  if (project.tier === "produkt" && project.focus)
    return (
      <MetalFill
        kind={project.focus === "sales" ? "rose" : "gunmetal"}
        className="size-1.5 shrink-0 rounded-full"
      />
    );
  return (
    <span
      className="size-1.5 shrink-0 rounded-full bg-text-3/60"
      aria-hidden="true"
    />
  );
}

function ProjectLink({
  project,
  nested,
}: {
  project: Project;
  nested?: boolean;
}) {
  return (
    <Link
      to="/projekte/$slug"
      params={{ slug: project.slug }}
      className={cx(itemClass, "h-7 font-normal", nested && "pl-7")}
      title={
        project.tier === "produkt" && project.focus
          ? `Fokus: ${project.focus === "sales" ? "Sales" : "Produkt"}`
          : undefined
      }
    >
      <ProjectDot project={project} />
      <span className="truncate">{project.name}</span>
    </Link>
  );
}

function ProjectTree() {
  const { tree } = useProjects();
  return (
    <div className="flex flex-col gap-4 rail-collapsed:hidden">
      {tiers.map((tier) => {
        const roots = tree(tier);
        if (!roots.length) return null;
        return (
          <section key={tier} aria-label={tierLabel[tier]}>
            <h2 className="px-2.5 pb-1 text-eyebrow font-medium uppercase text-text-3">
              {tierLabel[tier]}
            </h2>
            <ul className="flex flex-col gap-px">
              {roots.map((project) => (
                <li key={project.id}>
                  <ProjectLink project={project} />
                  {project.children.length > 0 && (
                    <ul className="flex flex-col gap-px">
                      {project.children.map((child) => (
                        <li key={child.id}>
                          <ProjectLink project={child} nested />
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
  const me = useMe();
  const signOut = useSignOut();
  const navigate = useNavigate();
  const { setHelpOpen } = useShell();
  return (
    <Menu
      align="start"
      label="Konto"
      trigger={
        <button
          type="button"
          className="press flex w-full items-center gap-2.5 rounded-control p-1.5 text-left outline-none hover-fine:bg-white/[0.05] focus-visible:ring-2 focus-visible:ring-chrome/50 rail-collapsed:justify-center"
        >
          <Avatar actor={me} me animateRing size="md" />
          <span className="min-w-0 flex-1 leading-tight rail-collapsed:sr-only">
            <span className="block truncate text-meta font-medium text-text">
              <ActorName actor={me} />
            </span>
            <span className="block truncate text-[12px] text-text-3">
              @{me.handle}
            </span>
          </span>
        </button>
      }
      items={[
        {
          label: "Einstellungen",
          icon: <IconSettings />,
          onSelect: openSettings,
        },
        {
          label: "Tastenkürzel",
          icon: <IconKeyboard />,
          shortcut: "help",
          onSelect: () => setHelpOpen(true),
        },
        {
          label: "Desktop-App",
          onSelect: () => void navigate({ to: "/desktop-app" }),
        },
        "separator",
        {
          label: "Abmelden",
          icon: <IconLogout />,
          onSelect: signOut,
        },
      ]}
    />
  );
}

/** The left rail: logo, compose, destinations, projects by tier, current user. */
export function Rail({ inDrawer = false }: { inDrawer?: boolean }) {
  const { openComposer, setPaletteOpen } = useShell();
  const inbox = useInboxCount();
  return (
    <nav
      aria-label="Hauptnavigation"
      data-rail-expanded={inDrawer ? "" : undefined}
      className={cx(
        "flex h-full flex-col gap-4 px-3 pt-4 pb-3",
        !inDrawer && "w-[220px] rail-collapsed:w-[60px] rail-collapsed:px-2",
      )}
    >
      <div className="flex items-center gap-2.5 px-1 rail-collapsed:flex-col rail-collapsed:px-0">
        <Link
          to="/"
          aria-label="Zack, Heute"
          className="flex items-center gap-2.5 rounded-control outline-none focus-visible:ring-2 focus-visible:ring-chrome/50"
        >
          <MetalFill
            kind="chrome"
            animate
            className="flex size-7 items-center justify-center rounded-[8px] text-[15px] font-semibold text-[#0b0d11] shadow-[inset_0_1px_0_rgb(255_255_255/0.9),0_1px_2px_rgb(0_0_0/0.5)]"
          >
            Z
          </MetalFill>
          <span className="text-[17px] font-semibold tracking-[-0.01em] rail-collapsed:sr-only">
            Zack
          </span>
        </Link>
        {!inDrawer && (
          <Tooltip content="Seitenleiste" shortcut="rail" side="right">
            <button
              type="button"
              onClick={toggleRail}
              aria-label="Seitenleiste ein- oder ausklappen"
              className="press ml-auto flex size-7 items-center justify-center rounded-control text-text-3 outline-none hover-fine:bg-white/[0.06] hover-fine:text-text focus-visible:ring-2 focus-visible:ring-chrome/50 rail-collapsed:ml-0"
            >
              <IconSidebar />
            </button>
          </Tooltip>
        )}
      </div>

      <div className="flex flex-col gap-1.5">
        <Button
          variant="primary"
          wide
          className="rail-collapsed:size-9 rail-collapsed:px-0"
          onClick={() => openComposer()}
          aria-label="Neue Aufgabe"
          animateMetal
          icon={<IconPlus />}
        >
          <span className="flex-1 text-left rail-collapsed:hidden">
            Neue Aufgabe
          </span>
          <Kbd
            shortcut="newTask"
            className="rail-collapsed:hidden [&_kbd]:border-black/15 [&_kbd]:bg-black/[0.06] [&_kbd]:text-[#2a2e35] [&_kbd]:shadow-none"
          />
        </Button>
        <button
          type="button"
          onClick={() => setPaletteOpen(true)}
          className={cx(itemClass, "font-normal")}
          aria-label="Suchen und Befehle"
        >
          <IconSearch className="shrink-0" />
          <span className="flex-1 text-left rail-collapsed:sr-only">
            Suchen
          </span>
          <Kbd shortcut="palette" className="rail-collapsed:hidden" />
        </button>
      </div>

      <div className="-mx-3 flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto px-3 rail-collapsed:-mx-2 rail-collapsed:items-center rail-collapsed:px-2">
        <ul className="flex flex-col gap-px">
          {primaryNav.map((item) => (
            <li key={item.to} className="relative">
              <NavLink
                item={item}
                count={item.to === "/inbox" ? inbox : undefined}
              />
            </li>
          ))}
        </ul>
        <ProjectTree />
        <ul className="flex flex-col gap-px">
          <li className="hidden rail-collapsed:block">
            <NavLink item={projectsNav} />
          </li>
          {secondaryNav.map((item) => (
            <li key={item.to}>
              <NavLink item={item} />
            </li>
          ))}
        </ul>
      </div>

      <CurrentUser />
    </nav>
  );
}
