import { useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { Command, defaultFilter } from "cmdk";
import { type ReactNode, useDeferredValue, useState } from "react";
import { opQuery } from "../lib/api";
import { useSignOut } from "../lib/auth-client";
import { openSettings } from "../settings/Settings";
import { allNav } from "../shell/nav";
import { toggleRail } from "../shell/Rail";
import { useOpenTask, useShell } from "../shell/shell-state";
import { openTranscript } from "../sources/TranscriptDrop";
import { useTaskActions } from "../tasks/actions";
import { statusLabel, type TaskCard, taskId, tierLabel } from "../tasks/model";
import { useTask } from "../tasks/queries";
import { requestBlocker } from "../tasks/TaskPanel";
import { Dialog } from "../ui/Dialog";
import {
  IconAll,
  IconBacklog,
  IconBlock,
  IconCheck,
  IconFlag,
  IconFolder,
  IconKeyboard,
  IconLogout,
  IconPause,
  IconPlay,
  IconPlus,
  IconSearch,
  IconSettings,
  IconSidebar,
  IconTranscript,
  IconTrash,
  IconUser,
  IconWiki,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { alleViews, type ShortcutId, shortcuts } from "./shortcuts";

const group =
  "[&_[cmdk-group-heading]]:px-3 [&_[cmdk-group-heading]]:pt-3 [&_[cmdk-group-heading]]:pb-1 [&_[cmdk-group-heading]]:text-eyebrow [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:uppercase [&_[cmdk-group-heading]]:text-text-3";

function Item({
  value,
  keywords,
  icon,
  shortcut,
  hint,
  onSelect,
  children,
}: {
  value: string;
  keywords?: string[];
  icon?: ReactNode;
  shortcut?: ShortcutId;
  hint?: ReactNode;
  onSelect: () => void;
  children: ReactNode;
}) {
  return (
    <Command.Item
      value={value}
      keywords={keywords}
      onSelect={onSelect}
      className="flex h-10 items-center gap-3 rounded-control px-3 text-meta text-text outline-none select-none data-[selected=true]:bg-white/[0.07]"
    >
      <span className="flex w-4 shrink-0 justify-center text-text-2">
        {icon}
      </span>
      <span className="min-w-0 flex-1 truncate">{children}</span>
      {hint && <span className="shrink-0 text-[12px] text-text-3">{hint}</span>}
      {shortcut && <Kbd shortcut={shortcut} />}
    </Command.Item>
  );
}

/**
 * ⌘K: go anywhere, act on the selected task, find tasks, projects and wiki
 * pages. Opens without animation: it is used many times a day.
 */
export function CommandPalette() {
  const { paletteOpen, setPaletteOpen } = useShell();
  return (
    <Dialog
      open={paletteOpen}
      onOpenChange={setPaletteOpen}
      title="Befehle und Suche"
      hideTitle
      animated={false}
      placement="top"
      className="overflow-hidden"
    >
      {paletteOpen && <Palette close={() => setPaletteOpen(false)} />}
    </Dialog>
  );
}

function Palette({ close }: { close: () => void }) {
  const shell = useShell();
  const navigate = useNavigate();
  const signOut = useSignOut();
  const openTask = useOpenTask();
  const actions = useTaskActions();
  const { t } = useSearch({ strict: false });
  const panelTask = useTask(t).data;
  const [query, setQuery] = useState("");
  const deferred = useDeferredValue(query.trim());
  const results = useQuery({
    ...opQuery("search", { query: deferred, limit: 6 }),
    enabled: deferred.length > 0,
    placeholderData: (previous) => previous,
  }).data;

  const task:
    | (Pick<TaskCard, "num" | "title" | "status" | "weight"> &
        Partial<TaskCard>)
    | null = panelTask ?? shell.selected;
  const run = (action: () => void) => () => {
    close();
    action();
  };
  // The pickers need the whole row: the list's, or the open panel's task.
  const card =
    shell.selected && task && shell.selected.num === task.num
      ? shell.selected
      : (panelTask ?? null);

  return (
    <Command
      label="Befehle und Suche"
      loop
      // The server already matched and ranked search results: keep its order.
      filter={(value, search, keywords) =>
        /^(task|project|doc)-/.test(value)
          ? 1
          : defaultFilter(value, search, keywords)
      }
    >
      <div className="flex items-center gap-3 border-b border-line px-4">
        <IconSearch size={16} className="shrink-0 text-text-3" />
        <Command.Input
          autoFocus
          value={query}
          onValueChange={setQuery}
          placeholder="Befehl oder Suche …"
          className="h-13 min-w-0 flex-1 bg-transparent text-body text-text outline-none placeholder:text-text-3"
        />
        <Kbd keys={["Esc"]} />
      </div>
      <Command.List className="max-h-[min(440px,60vh)] scroll-py-2 overflow-y-auto p-1.5">
        <Command.Empty className="px-3 py-8 text-center text-meta text-text-2">
          Nichts gefunden.
        </Command.Empty>

        {task && (
          <Command.Group
            heading={`${taskId(task.num)} · ${task.title}`}
            className={`${group} [&_[cmdk-group-heading]]:truncate [&_[cmdk-group-heading]]:normal-case [&_[cmdk-group-heading]]:tracking-normal`}
          >
            {task.status === "draft" ? (
              <>
                <Item
                  value="Freigeben"
                  icon={<IconCheck size={14} />}
                  shortcut="task.assign"
                  onSelect={run(() => actions.approve(task))}
                >
                  Entwurf freigeben
                </Item>
                <Item
                  value="Verwerfen"
                  icon={<IconTrash size={14} />}
                  shortcut="task.done"
                  onSelect={run(() => actions.reject(task))}
                >
                  Entwurf verwerfen
                </Item>
              </>
            ) : (
              <>
                <Item
                  value="Erledigt"
                  icon={<IconCheck size={14} />}
                  shortcut="task.done"
                  onSelect={run(() => actions.complete(task))}
                >
                  Als erledigt markieren
                </Item>
                <Item
                  value={task.status === "doing" ? "Pausieren" : "Starten"}
                  icon={
                    task.status === "doing" ? (
                      <IconPause size={14} />
                    ) : (
                      <IconPlay size={14} />
                    )
                  }
                  shortcut="task.start"
                  onSelect={run(() => actions.toggleStart(task))}
                >
                  {task.status === "doing" ? "Pausieren" : "Starten"}
                </Item>
                <Item
                  value="Backlog"
                  icon={<IconBacklog size={14} />}
                  shortcut="task.backlog"
                  onSelect={run(() => actions.toBacklog(task))}
                >
                  In den Backlog
                </Item>
              </>
            )}
            {card && (
              <>
                <Item
                  value="Zuweisen"
                  icon={<IconUser size={14} />}
                  shortcut="task.assign"
                  onSelect={run(() => shell.openPicker("assignee", card))}
                >
                  Zuweisen …
                </Item>
                <Item
                  value="Priorität"
                  icon={<IconFlag size={14} />}
                  shortcut="task.priority"
                  onSelect={run(() => shell.openPicker("priority", card))}
                >
                  Priorität ändern …
                </Item>
                <Item
                  value="Projekt verschieben"
                  icon={<IconFolder size={14} />}
                  shortcut="task.project"
                  onSelect={run(() => shell.openPicker("project", card))}
                >
                  In anderes Projekt …
                </Item>
                {card.blocker ? (
                  <Item
                    value="Blocker aufheben"
                    icon={<IconBlock size={14} />}
                    onSelect={run(() => actions.unblock(card))}
                  >
                    Blocker aufheben
                  </Item>
                ) : (
                  <Item
                    value="Blocker setzen Blockiert"
                    icon={<IconBlock size={14} />}
                    onSelect={run(() => {
                      openTask(card.num);
                      requestBlocker(card.num);
                    })}
                  >
                    Blocker setzen …
                  </Item>
                )}
              </>
            )}
            {t !== task.num && (
              <Item
                value="Öffnen Details"
                icon={<IconSearch size={14} />}
                shortcut="list.open"
                onSelect={run(() => openTask(task.num))}
              >
                Details öffnen
              </Item>
            )}
            <Item
              value="Papierkorb Löschen"
              icon={<IconTrash size={14} />}
              onSelect={run(() => actions.toTrash(task))}
            >
              In den Papierkorb
            </Item>
          </Command.Group>
        )}

        {results && deferred && (
          <>
            {results.tasks.length > 0 && (
              <Command.Group heading="Aufgaben" className={group}>
                {results.tasks.map((result) => (
                  <Item
                    key={result.num}
                    value={`task-${result.num} ${result.title}`}
                    keywords={[deferred]}
                    hint={statusLabel[result.status]}
                    onSelect={run(() => openTask(result.num))}
                  >
                    <span className="mr-2 shrink-0 font-mono whitespace-nowrap text-[12px] text-text-3">
                      {taskId(result.num)}
                    </span>
                    {result.title}
                  </Item>
                ))}
              </Command.Group>
            )}
            {results.projects.length > 0 && (
              <Command.Group heading="Projekte" className={group}>
                {results.projects.map((project) => (
                  <Item
                    key={project.slug}
                    value={`project-${project.slug} ${project.name}`}
                    keywords={[deferred]}
                    icon={<IconFolder size={14} />}
                    hint={tierLabel[project.tier]}
                    onSelect={run(
                      () =>
                        void navigate({
                          to: "/projekte/$slug",
                          params: { slug: project.slug },
                        }),
                    )}
                  >
                    {project.name}
                  </Item>
                ))}
              </Command.Group>
            )}
            {results.docs.length > 0 && (
              <Command.Group heading="Wiki" className={group}>
                {results.docs.map((doc) => (
                  <Item
                    key={doc.slug}
                    value={`doc-${doc.slug} ${doc.title}`}
                    keywords={[deferred]}
                    icon={<IconWiki size={14} />}
                    onSelect={run(
                      () =>
                        void navigate({
                          to: "/wiki/$slug",
                          params: { slug: doc.slug },
                        }),
                    )}
                  >
                    {doc.title}
                  </Item>
                ))}
              </Command.Group>
            )}
          </>
        )}

        <Command.Group heading="Aktionen" className={group}>
          <Item
            value="Neue Aufgabe"
            keywords={["anlegen", "erstellen"]}
            icon={<IconPlus size={14} />}
            shortcut="newTask"
            onSelect={run(() => shell.openComposer())}
          >
            Neue Aufgabe
          </Item>
          <Item
            value={shortcuts["project.new"].label}
            icon={<IconFolder size={14} />}
            shortcut="project.new"
            onSelect={run(
              () => void navigate({ to: "/projekte", search: { neu: true } }),
            )}
          >
            {shortcuts["project.new"].label}
          </Item>
          <Item
            value={shortcuts["wiki.new"].label}
            icon={<IconWiki size={14} />}
            shortcut="wiki.new"
            onSelect={run(
              () => void navigate({ to: "/wiki", search: { neu: true } }),
            )}
          >
            {shortcuts["wiki.new"].label}
          </Item>
          <Item
            value={shortcuts["agent.new"].label}
            icon={<IconUser size={14} />}
            shortcut="agent.new"
            onSelect={run(
              () => void navigate({ to: "/agents", search: { neu: true } }),
            )}
          >
            {shortcuts["agent.new"].label}
          </Item>
          <Item
            value="Transkript hier ablegen"
            keywords={["meeting", "treffen", "protokoll", "datei"]}
            icon={<IconTranscript size={14} />}
            shortcut="transcript"
            onSelect={run(openTranscript)}
          >
            Transkript hier ablegen
          </Item>
          <Item
            value="Tastenkürzel"
            keywords={["hilfe", "shortcuts"]}
            icon={<IconKeyboard size={14} />}
            shortcut="help"
            onSelect={run(() => shell.setHelpOpen(true))}
          >
            Tastenkürzel anzeigen
          </Item>
          <Item
            value="Seitenleiste"
            keywords={["rail", "einklappen"]}
            icon={<IconSidebar size={14} />}
            shortcut="rail"
            onSelect={run(toggleRail)}
          >
            Seitenleiste ein- oder ausklappen
          </Item>
        </Command.Group>

        <Command.Group heading="Gehe zu" className={group}>
          {allNav.map((item) => (
            <Item
              key={item.to}
              value={`Gehe zu ${item.label}`}
              icon={<item.icon size={14} />}
              shortcut={item.shortcut}
              onSelect={run(() => void navigate({ to: item.to }))}
            >
              {item.label}
            </Item>
          ))}
          {alleViews.map((view) => {
            const id = `alle.${view}` as const;
            return (
              <Item
                key={id}
                value={shortcuts[id].label}
                icon={<IconAll size={14} />}
                shortcut={id}
                onSelect={run(
                  () =>
                    void navigate({
                      to: "/alle",
                      search: (previous) => ({ ...previous, ansicht: view }),
                      resetScroll: false,
                    }),
                )}
              >
                {shortcuts[id].label}
              </Item>
            );
          })}
        </Command.Group>

        <Command.Group heading="Konto" className={group}>
          <Item
            value="Einstellungen"
            keywords={["name", "kürzel", "ton", "sound"]}
            icon={<IconSettings size={14} />}
            onSelect={run(openSettings)}
          >
            Einstellungen
          </Item>
          <Item
            value="Abmelden"
            keywords={["logout"]}
            icon={<IconLogout size={14} />}
            onSelect={run(signOut)}
          >
            Abmelden
          </Item>
        </Command.Group>
      </Command.List>
    </Command>
  );
}
