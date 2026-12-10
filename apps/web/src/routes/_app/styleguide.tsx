import { createFileRoute } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import type { Actor, Project, TaskCard } from "../../tasks/model";
import { TaskCheck, TaskRow } from "../../tasks/TaskRow";
import { Avatar } from "../../ui/Avatar";
import { Button } from "../../ui/Button";
import { Chip, FieldChip } from "../../ui/Chip";
import { Dialog, Sheet } from "../../ui/Dialog";
import { EmptyState } from "../../ui/EmptyState";
import { FieldMessage, Input, Textarea } from "../../ui/Input";
import {
  IconCalendar,
  IconCheck,
  IconFolder,
  IconPlay,
  IconPlus,
  IconTrash,
  IconUser,
  WeightGlyph,
} from "../../ui/icons";
import { Kbd } from "../../ui/Kbd";
import { Menu, Popover } from "../../ui/Menu";
import { MetalFill, useMetalRing } from "../../ui/Metal";
import { toast, undoToast } from "../../ui/Toast";
import { Tooltip } from "../../ui/Tooltip";

/** Hidden page: every primitive and state, including worst-case data. */
export const Route = createFileRoute("/_app/styleguide")({
  head: () => ({ meta: [{ title: "Styleguide · Zack" }] }),
  component: Styleguide,
});

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-4 border-t border-line py-8">
      <h2 className="text-eyebrow font-medium text-text-3">{title}</h2>
      {children}
    </section>
  );
}

const Row = ({ children }: { children: ReactNode }) => (
  <div className="flex flex-wrap items-center gap-3">{children}</div>
);

const human = (handle: string, name: string): Actor => ({
  id: handle,
  handle,
  name,
  kind: "human",
  role: "member",
  color: null,
  ownerId: null,
  workFrom: null,
  disabledAt: null,
  capabilityProfile: null,
  actionPolicy: null,
  autonomyPreset: null,
  slackUserId: null,
  signedIn: true,
  language: null,
  recipientLanguage: "de",
  dailyCapacityMinutes: null,
  createdAt: "2026-01-01T00:00:00.000Z",
});
const robin = human("robin", "Robin Albrecht");
const jonas = human("jonas", "Jonas Weber");
const agent: Actor = {
  ...human("claude-robin", "Claude (Robin)"),
  kind: "agent",
};
const project = (name: string, tier: Project["tier"]): Project => ({
  id: name,
  slug: name.toLowerCase(),
  name,
  tier,
  parentId: null,
  focus: null,
  color: null,
  sort: 0,
  statusText: null,
  statusAt: null,
  statusBy: null,
  archivedAt: null,
  dormantAt: null,
  lastActivityAt: null,
  clientId: null,
  client: null,
  billable: false,
  note: null,
  externalRef: null,
  budgetMinutes: null,
  budgetMonthly: false,
  open: { total: 0, sales: 0, produkt: 0 },
  createdAt: "2026-01-01T00:00:00.000Z",
});
const praxis = project("Praxisfunk", "produkt");
const longProject = project(
  "Kanzlei Morgenfeld · Mandantenportal und Datenmigration der Altakten",
  "beratung",
);

let next = 900;
const card = (fields: Partial<TaskCard>): TaskCard => ({
  id: String(next),
  num: next++,
  title: "Demo-Termin mit Praxis Dr. Hagen vorbereiten",
  previousRun: null,
  stand: null,
  clarifications: null,
  preview: null,
  status: "todo",
  weight: "easy",
  priority: "mid",
  assignee: "robin",
  assigneeKind: "human",
  creator: "robin",
  creatorKind: "human",
  project: "praxisfunk",
  side: null,
  tags: [],
  plannedOn: null,
  dueOn: null,
  expiresAt: null,
  trashedAt: null,
  blocker: null,
  updatedAt: new Date().toISOString(),
  voiceFileId: null,
  trackedSeconds: 0,
  timing: [],
  idea: null,
  experimentId: null,
  record: false,
  unconfirmed: false,
  ...fields,
});
const inDays = (days: number) =>
  new Date(Date.now() + days * 86_400_000).toISOString();

const rows: {
  label: string;
  task: TaskCard;
  props?: Partial<Parameters<typeof TaskRow>[0]>;
}[] = [
  {
    label: "Offen",
    task: card({ side: "sales", dueOn: inDays(2).slice(0, 10) }),
  },
  {
    label: "In Arbeit, hohe Priorität",
    task: card({ status: "doing", priority: "high", weight: "hard" }),
  },
  {
    label: "Ausgewählt",
    task: card({ weight: "big", side: "produkt" }),
    props: { selected: true },
  },
  {
    label: "Blockiert",
    task: card({
      blocker: "Warten auf die überarbeitete SLA-Anlage vom Anbieter.",
    }),
  },
  {
    label: "Entwurf vom Agent",
    task: card({ status: "draft", creator: "claude-robin" }),
    props: { creator: agent },
  },
  {
    label: "Wartet auf Freigabe",
    task: card({ status: "review", weight: "big", assignee: "jonas" }),
    props: { assignee: jonas },
  },
  {
    label: "Backlog, läuft morgen ab",
    task: card({ status: "backlog", expiresAt: inDays(1) }),
  },
  {
    label: "Niemand zugewiesen",
    task: card({ assignee: null }),
    props: { assignee: undefined },
  },
  {
    label: "Worst case: lange Wörter, langes Projekt, alles gesetzt",
    task: card({
      title:
        "Datenschutz-Folgenabschätzungsdokumentationsanforderungsliste für das Mandantenportal mit der externen Beraterin durchgehen",
      status: "doing",
      priority: "high",
      weight: "big",
      side: "sales",
      dueOn: inDays(30).slice(0, 10),
      creator: "claude-robin",
    }),
    props: { project: longProject, creator: agent },
  },
  {
    label: "Worst case: ein Zeichen, kein Projekt",
    task: card({ title: "x", project: null }),
    props: { project: undefined },
  },
];

function Styleguide() {
  const [dialog, setDialog] = useState(false);
  const [sheet, setSheet] = useState(false);
  const ring = useMetalRing({ kind: "gold", width: 1.5 });
  return (
    <PageColumn>
      <PageHeader title="Styleguide" meta="Alle Bausteine und Zustände" />

      <Section title="Buttons">
        <Row>
          <Button
            variant="primary"
            icon={<IconPlus size={14} />}
            shortcut="newTask"
          >
            Neue Aufgabe
          </Button>
          <Button variant="secondary">Sekundär</Button>
          <Button variant="ghost">Ghost</Button>
          <Button variant="danger" icon={<IconTrash size={14} />}>
            Löschen
          </Button>
          <Button
            variant="secondary"
            square
            aria-label="Starten"
            icon={<IconPlay size={14} />}
          />
        </Row>
        <Row>
          <Button variant="primary" size="sm">
            Klein
          </Button>
          <Button variant="primary" size="lg">
            Groß
          </Button>
          <Button variant="primary" disabled>
            Deaktiviert
          </Button>
          <Button variant="secondary" disabled>
            Deaktiviert
          </Button>
        </Row>
      </Section>

      <Section title="Metall">
        <Row>
          {(["chrome", "gold", "rose", "gunmetal"] as const).map((kind) => (
            <MetalFill
              key={kind}
              kind={kind}
              label={kind}
              className="h-10 w-24 rounded-control"
            />
          ))}
        </Row>
        <Row>
          <span
            {...ring.props}
            className={`${ring.className} rounded-card px-4 py-3 text-meta`}
          >
            Goldener Ring, statisch
          </span>
          <MetalFill kind="gold" className="h-4 w-[3px] rounded-full" />
          <span className="text-meta text-text-2">Prioritätsbalken</span>
          <MetalFill kind="rose" className="size-1.5 rounded-full" />
          <span className="text-meta text-text-2">Sales</span>
          <MetalFill kind="gunmetal" className="size-1.5 rounded-full" />
          <span className="text-meta text-text-2">Produkt</span>
        </Row>
      </Section>

      <Section title="Chips">
        <Row>
          <Chip>Standard</Chip>
          <Chip tone="draft">Entwurf</Chip>
          <Chip tone="gold">Freigabe</Chip>
          <Chip tone="warn">Blockiert</Chip>
          <Chip tone="danger">1d</Chip>
          <Chip tone="ok" icon={<IconCheck size={12} />}>
            Erledigt
          </Chip>
        </Row>
        <Row>
          <FieldChip
            label="Wer"
            value="Robin Albrecht"
            icon={<Avatar actor={robin} size="xs" />}
          />
          <FieldChip label="Projekt" icon={<IconFolder size={14} />} />
          <FieldChip
            label="Gewicht"
            value="Groß"
            icon={<WeightGlyph weight="big" />}
          />
          <FieldChip label="Fällig" icon={<IconCalendar size={14} />} />
        </Row>
      </Section>

      <Section title="Avatare">
        <Row>
          <Avatar actor={robin} size="lg" me />
          <Avatar actor={jonas} size="lg" />
          <Avatar actor={agent} size="lg" />
          <Avatar actor={robin} size="md" me />
          <Avatar actor={jonas} size="sm" />
          <Avatar actor={agent} size="xs" />
        </Row>
      </Section>

      <Section title="Tasten">
        <Row>
          <Kbd shortcut="palette" />
          <Kbd shortcut="nav.heute" />
          <Kbd shortcut="list.down" all />
          <Kbd keys={["Esc"]} />
        </Row>
      </Section>

      <Section title="Eingaben">
        <div className="grid max-w-md gap-3">
          <Input placeholder="name@firma.example" aria-label="Beispiel" />
          <Input defaultValue="Zu lang" aria-label="Fehler" aria-invalid />
          <FieldMessage>Zu lang: 168/120 Zeichen. Bitte kürzen.</FieldMessage>
          <Input placeholder="Deaktiviert" aria-label="Deaktiviert" disabled />
          <Textarea placeholder="Wächst mit dem Text" aria-label="Mehrzeilig" />
        </div>
      </Section>

      <Section title="Menüs, Popover, Tooltip">
        <Row>
          <Menu
            label="Aktionen"
            trigger={<Button>Menü</Button>}
            items={[
              {
                label: "Starten",
                icon: <IconPlay />,
                shortcut: "task.start",
                onSelect: () => {},
              },
              {
                label: "Zuweisen",
                icon: <IconUser />,
                shortcut: "task.assign",
                onSelect: () => {},
              },
              { label: "Nicht verfügbar", onSelect: () => {}, disabled: true },
              "separator",
              {
                label: "In den Papierkorb",
                icon: <IconTrash />,
                tone: "danger",
                onSelect: () => {},
              },
            ]}
          />
          <Popover
            trigger={<Button>Popover</Button>}
            className="w-64 p-4 text-meta text-text-2"
          >
            Popover schweben auf Glas und folgen ihrem Auslöser.
          </Popover>
          <Tooltip content="Neue Aufgabe" shortcut="newTask">
            <Button variant="ghost">Tooltip</Button>
          </Tooltip>
        </Row>
      </Section>

      <Section title="Dialog, Sheet, Toast">
        <Row>
          <Button onClick={() => setDialog(true)}>Dialog</Button>
          <Button onClick={() => setSheet(true)}>Sheet</Button>
          <Button
            onClick={() =>
              toast("Angelegt · Z-48", { description: "Rückruf Praxis Hagen" })
            }
          >
            Toast
          </Button>
          <Button
            onClick={() =>
              undoToast("Erledigt · Z-12", () => toast("Rückgängig gemacht."))
            }
          >
            Toast mit Rückgängig
          </Button>
          <Button onClick={() => toast.error("Keine Verbindung zum Server.")}>
            Fehler
          </Button>
        </Row>
        <Dialog
          open={dialog}
          onOpenChange={setDialog}
          title="Dialog"
          description="Für seltene Entscheidungen."
        >
          <div className="flex justify-end gap-2 p-5">
            <Button variant="ghost" onClick={() => setDialog(false)}>
              Abbrechen
            </Button>
            <Button variant="primary" onClick={() => setDialog(false)}>
              Bestätigen
            </Button>
          </div>
        </Dialog>
        <Sheet open={sheet} onOpenChange={setSheet} title="Sheet" scope="modal">
          <div className="p-6 text-body text-text-2">
            Das Panel für Details, 480 px breit.
          </div>
        </Sheet>
      </Section>

      <Section title="Leerer Zustand">
        <div className="rounded-card border border-line">
          <EmptyState
            action={<Button variant="secondary">Aufgabe hinzufügen</Button>}
          >
            Alles erledigt.
          </EmptyState>
        </div>
      </Section>

      <Section title="Aufgaben">
        <Row>
          {(["draft", "todo", "doing", "review", "done"] as const).map(
            (status) => (
              <span
                key={status}
                className="flex items-center gap-2 text-meta text-text-2"
              >
                <TaskCheck
                  status={status}
                  done={status === "done"}
                  label={status}
                />
                {status}
              </span>
            ),
          )}
        </Row>
        <div className="flex flex-col gap-1">
          {rows.map(({ label, task, props }) => (
            <div key={task.num}>
              <p className="px-3.5 pt-3 pb-1 text-[12px] text-text-3">
                {label}
              </p>
              <TaskRow
                task={task}
                assignee={robin}
                project={praxis}
                creator={robin}
                meHandle="robin"
                onOpen={() => {}}
                onCheck={() => {}}
                {...props}
              />
            </div>
          ))}
        </div>
      </Section>
    </PageColumn>
  );
}
