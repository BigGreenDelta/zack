import { useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { Command, defaultFilter } from "cmdk";
import { type ReactNode, useDeferredValue, useState } from "react";
import { ideaId, stageLabel } from "../ideas/model";
import { openQuickIdea } from "../ideas/QuickIdeaDialog";
import { opQuery } from "../lib/api";
import { useSignOut } from "../lib/auth-client";
import { openSettings } from "../settings/Settings";
import { useAreaOn, usePlaceVisible } from "../shell/areas";
import { useProjects } from "../shell/data";
import { allNav } from "../shell/nav";
import { toggleRail } from "../shell/Rail";
import { useOpenTask, useShell } from "../shell/shell-state";
import { openTranscript } from "../sources/TranscriptDrop";
import { useTaskActions } from "../tasks/actions";
import { statusLabel, type TaskCard, taskId, tierLabel } from "../tasks/model";
import { useTask } from "../tasks/queries";
import { requestBlocker } from "../tasks/TaskPanel";
import { useTimer } from "../time/Timer";
import { Bead } from "../ui/Bead";
import { Dialog } from "../ui/Dialog";
import {
  IconAll,
  IconAsse,
  IconBacklog,
  IconBlock,
  IconBulb,
  IconCheck,
  IconClock,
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
  IconToday,
  IconTranscript,
  IconTrash,
  IconUser,
  IconWiki,
} from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { ringState, StateRing } from "../ui/StateRing";
import { alleViews, type ShortcutId, shortcuts } from "./shortcuts";

const group =
  "[&_[cmdk-group-heading]]:px-3.5 [&_[cmdk-group-heading]]:pt-3.5 [&_[cmdk-group-heading]]:pb-1.5 [&_[cmdk-group-heading]]:text-eyebrow [&_[cmdk-group-heading]]:font-semibold [&_[cmdk-group-heading]]:text-text-3";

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
      className="group/item flex h-[42px] items-center gap-3 rounded-[12px] px-3.5 text-[14.5px] font-medium text-text outline-none select-none data-[selected=true]:bg-[linear-gradient(180deg,rgb(140_175_255/0.24),rgb(111_157_255/0.12))] data-[selected=true]:shadow-[inset_0_0_0_1px_rgb(150_185_255/0.34),inset_0_1px_0_rgb(255_255_255/0.2)] pointer-coarse:h-12"
    >
      <span className="flex w-[18px] shrink-0 justify-center text-text-2 group-data-[selected=true]/item:text-text">
        {icon}
      </span>
      <span className="flex min-w-0 flex-1 items-baseline truncate">
        {children}
      </span>
      {hint && (
        <span className="shrink-0 text-[12.5px] font-normal text-text-2">
          {hint}
        </span>
      )}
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
      className="overflow-hidden sm:w-[min(660px,calc(100vw-32px))] sm:rounded-[26px]"
    >
      {paletteOpen && <Palette close={() => setPaletteOpen(false)} />}
    </Dialog>
  );
}

function Palette({ close }: { close: () => void }) {
  const shell = useShell();
  const timer = useTimer();
  const visible = usePlaceVisible();
  const ideas = useAreaOn("ideas");
  const asse = useAreaOn("asse");
  const wiki = useAreaOn("wiki");
  const projects = useProjects();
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
        /^(task|project|doc|idea|asset|win)-/.test(value)
          ? 1
          : defaultFilter(value, search, keywords)
      }
    >
      <div className="flex items-center gap-3.5 border-b border-line px-5">
        <IconSearch size={19} className="shrink-0 text-text-2" />
        <Command.Input
          autoFocus
          value={query}
          onValueChange={setQuery}
          placeholder="Befehl oder Suche …"
          data-own-size
          className="h-[60px] min-w-0 flex-1 bg-transparent text-[18px] font-medium text-text outline-none placeholder:font-normal placeholder:text-text-3"
        />
        <Kbd keys={["Esc"]} className="max-sm:hidden" />
      </div>
      <Command.List className="max-h-[min(440px,56vh)] scroll-py-2 overflow-y-auto overscroll-contain p-2">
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
                {!["draft", "done", "trash"].includes(card.status) && (
                  <Item
                    value="Tag planen Einplanen"
                    keywords={["planen", "freitag", "morgen", "heute", "datum"]}
                    icon={<IconToday size={14} />}
                    shortcut="task.plan"
                    onSelect={run(() => shell.openPicker("plan", card))}
                  >
                    Für Tag einplanen …
                  </Item>
                )}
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
                    icon={<StateRing state={ringState(result)} size={16} />}
                    hint={statusLabel[result.status]}
                    onSelect={run(() => openTask(result.num))}
                  >
                    <span className="truncate">{result.title}</span>
                    <span className="ml-2 shrink-0 font-mono text-[12px] font-normal whitespace-nowrap text-text-3">
                      {taskId(result.num)}
                    </span>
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
                    icon={<Bead hue={projects.hue(project.slug)} />}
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
            {results.ideas && results.ideas.length > 0 && (
              <Command.Group heading="Ideen" className={group}>
                {results.ideas.map((idea) => (
                  <Item
                    key={idea.num}
                    value={`idea-${idea.num} ${idea.title}`}
                    keywords={[deferred]}
                    icon={<IconBulb size={14} />}
                    hint={stageLabel[idea.stage]}
                    onSelect={run(
                      () =>
                        void navigate({
                          to: "/ideen/$ref",
                          params: { ref: ideaId(idea.num) },
                        }),
                    )}
                  >
                    <span className="truncate">{idea.title}</span>
                    <span className="ml-2 shrink-0 font-mono text-[12px] font-normal whitespace-nowrap text-text-3">
                      {ideaId(idea.num)}
                    </span>
                  </Item>
                ))}
              </Command.Group>
            )}
            {asse && results.assets.length + results.wins.length > 0 && (
              <Command.Group heading="Asse" className={group}>
                {results.assets.map((asset) => (
                  <Item
                    key={asset.id}
                    value={`asset-${asset.id}`}
                    icon={<IconAsse size={14} />}
                    onSelect={run(
                      () =>
                        void navigate({
                          to: "/asse",
                          search: { ass: asset.id },
                        }),
                    )}
                  >
                    <span className="truncate">{asset.title}</span>
                  </Item>
                ))}
                {results.wins.map((win) => (
                  <Item
                    key={win.id}
                    value={`win-${win.id}`}
                    icon={<IconFlag size={14} />}
                    onSelect={run(
                      () =>
                        void navigate({
                          to: "/asse",
                          search: { tab: "erfolge", erfolg: win.id },
                        }),
                    )}
                  >
                    <span className="truncate">{win.title}</span>
                  </Item>
                ))}
              </Command.Group>
            )}
            {wiki && results.docs.length > 0 && (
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
          {timer && (
            <Item
              value={timer.entry ? "Timer stoppen" : "Timer starten"}
              icon={<IconClock size={14} />}
              shortcut="time.toggle"
              onSelect={run(timer.entry ? timer.stop : timer.openStart)}
            >
              {timer.entry ? "Timer stoppen" : "Timer starten"}
            </Item>
          )}
          {timer?.entry && (
            <Item
              value="Timer wechseln"
              icon={<IconClock size={14} />}
              onSelect={run(timer.openStart)}
            >
              Timer wechseln
            </Item>
          )}
          {timer && (
            <Item
              value="Zeit nachtragen"
              icon={<IconClock size={14} />}
              onSelect={run(() =>
                timer.log(
                  task
                    ? {
                        task: task.num,
                        project: task.project ?? undefined,
                        taskTitle: task.title,
                      }
                    : undefined,
                ),
              )}
            >
              Zeit nachtragen
            </Item>
          )}
          <Item
            value="Neue Aufgabe"
            keywords={["anlegen", "erstellen"]}
            icon={<IconPlus size={14} />}
            shortcut="newTask"
            onSelect={run(() => shell.openComposer())}
          >
            Neue Aufgabe
          </Item>
          {ideas && (
            <Item
              value="Idee festhalten"
              keywords={["ideen", "ideenboerse", "brainstorm", "funke"]}
              icon={<IconBulb size={14} />}
              shortcut="idea.new"
              onSelect={run(openQuickIdea)}
            >
              Idee festhalten
            </Item>
          )}
          {asse && (
            <Item
              value="Erfolg festhalten"
              keywords={["Asse", "Lob", "Anhaltspunkt"]}
              icon={<IconFlag size={14} />}
              onSelect={run(() => shell.setWinCaptureOpen(true))}
            >
              Erfolg festhalten
            </Item>
          )}
          <Item
            value="Neues Projekt"
            icon={<IconFolder size={14} />}
            onSelect={run(
              () => void navigate({ to: "/projekte", search: { neu: true } }),
            )}
          >
            Neues Projekt
          </Item>
          {wiki && (
            <Item
              value="Neue Seite im Wiki"
              icon={<IconWiki size={14} />}
              onSelect={run(
                () => void navigate({ to: "/wiki", search: { neu: true } }),
              )}
            >
              Neue Seite im Wiki
            </Item>
          )}
          <Item
            value="Neuer Agent"
            icon={<IconUser size={14} />}
            onSelect={run(
              () => void navigate({ to: "/agents", search: { neu: true } }),
            )}
          >
            Neuer Agent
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
          {allNav
            .filter((item) => visible(item.to))
            .map((item) => (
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
          <Item
            value="Gehe zu Papierkorb"
            keywords={[
              "papierkorb",
              "trash",
              "gelöscht",
              "weggeworfen",
              "müll",
            ]}
            icon={<IconTrash size={14} />}
            onSelect={run(
              () =>
                void navigate({
                  to: "/backlog",
                  search: { tab: "papierkorb" },
                }),
            )}
          >
            Papierkorb
          </Item>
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
      <div className="flex h-10 items-center gap-4 border-t border-line px-5 text-[12.5px] text-text-3 max-sm:hidden">
        <span className="flex items-center gap-1.5">
          <Kbd keys={["↑"]} />
          <Kbd keys={["↓"]} /> wählen
        </span>
        <span className="flex items-center gap-1.5">
          <Kbd keys={["↵"]} /> öffnen
        </span>
        <span className="ml-auto">Jede Aktion geht auch per MCP und CLI</span>
      </div>
    </Command>
  );
}
