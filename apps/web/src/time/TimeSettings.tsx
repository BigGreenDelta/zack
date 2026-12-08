import { useQuery } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { type ComponentProps, useId, useState } from "react";
import { errorText, opQuery } from "../lib/api";
import { useActors, useMe, useProjects } from "../shell/data";
import type { Actor, Project } from "../tasks/model";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input, Textarea } from "../ui/Input";
import { IconPlus, IconSettings } from "../ui/icons";
import { toast } from "../ui/Toast";
import { useTimeSettings, useTimeWrite } from "./actions";
import { ProjectBudgetBadge } from "./BudgetWarning";
import {
  decimal,
  duration,
  localDate,
  money,
  type TimeSettings as Settings,
} from "./model";
import { ReminderSettings } from "./Reminders";
import { ChoiceField } from "./Report";
import { CapacityBar, Quiet, TimeSection } from "./ui";

type Client = OpOutput<"client.list">[number];
const roundOptions: [string, string][] = [
  ["0", "Exakt"],
  ["6", "6 Minuten"],
  ["15", "15 Minuten"],
];
const days = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
const euro = (value: number | null | undefined) =>
  value == null ? "" : (value / 100).toFixed(2).replace(".", ",");
function asCents(input: string) {
  if (!input.trim()) return null;
  if (!/^\d+(?:[,.]\d{1,2})?$/.test(input.trim()))
    throw new Error(
      "Gib einen Stundensatz mit höchstens zwei Nachkommastellen ein.",
    );
  return Math.round(Number(input.replace(",", ".")) * 100);
}
function asRounding(value: string): 0 | 6 | 15 {
  return value === "6" ? 6 : value === "15" ? 15 : 0;
}
function TextField({
  label,
  ...props
}: ComponentProps<typeof Input> & { label: string }) {
  const id = useId();
  return (
    <label htmlFor={id} className="time-field">
      {label}
      <Input id={id} {...props} />
    </label>
  );
}
function NoteField({
  label,
  ...props
}: ComponentProps<typeof Textarea> & { label: string }) {
  const id = useId();
  return (
    <label htmlFor={id} className="time-field">
      {label}
      <Textarea id={id} {...props} />
    </label>
  );
}

export function TimeSettingsButton() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button
        size="sm"
        square
        variant="ghost"
        className="max-md:!size-11"
        aria-label="Zeiteinstellungen"
        title="Zeiteinstellungen"
        icon={<IconSettings size={19} />}
        onClick={() => setOpen(true)}
      />
      <Dialog
        open={open}
        onOpenChange={setOpen}
        title="Zeiteinstellungen"
        className="max-h-[86vh] overflow-y-auto sm:!w-[min(840px,calc(100vw-32px))]"
      >
        {open && <TimeSettings />}
      </Dialog>
    </>
  );
}

function TimeSettings() {
  const me = useMe();
  const { config } = useTimeSettings();
  const { humans } = useActors();
  const projects = useProjects();
  const owner = me.role === "owner";
  const clients =
    useQuery({ ...opQuery("client.list", { archived: true }), enabled: owner })
      .data ?? [];
  const [client, setClient] = useState<Client | "new">();
  const [person, setPerson] = useState("");
  const [project, setProject] = useState("");
  const staff = humans.find(({ handle }) => handle === person);
  const target = projects.bySlug.get(project);
  if (!config)
    return (
      <div className="p-5">
        <Quiet>Einstellungen werden geladen …</Quiet>
      </div>
    );
  if (!owner)
    return (
      <div className="space-y-3 p-5 text-body">
        <dl className="grid gap-3 sm:grid-cols-2">
          <div>
            <dt className="text-meta text-text-3">Kapazität pro Arbeitstag</dt>
            <dd className="font-mono">
              {duration(
                (me.dailyCapacityMinutes ?? config.dailyCapacityMinutes) * 60,
              )}{" "}
              Std.
            </dd>
          </div>
          <div>
            <dt className="text-meta text-text-3">Arbeitstage</dt>
            <dd>{config.workdays.map((day) => days[day - 1]).join(", ")}</dd>
          </div>
          <div>
            <dt className="text-meta text-text-3">Zeitzone</dt>
            <dd>{config.timezone}</dd>
          </div>
          <div>
            <dt className="text-meta text-text-3">Pflichtfelder</dt>
            <dd>
              {[
                config.requireProject ? "Projekt" : "",
                config.requireDescription ? "Beschreibung" : "",
              ]
                .filter(Boolean)
                .join(", ") || "Keine"}
            </dd>
          </div>
        </dl>
        <ReminderSettings />
      </div>
    );
  return (
    <div className="space-y-4 p-5">
      <TimeSection title="Arbeitsbereich">
        <Workspace config={config} />
      </TimeSection>
      <ReminderSettings />
      <TimeSection
        title="Kunden"
        action={
          <Button
            variant="ghost"
            size="sm"
            icon={<IconPlus size={14} />}
            onClick={() => setClient("new")}
          >
            Kunde hinzufügen
          </Button>
        }
      >
        {client ? (
          <ClientForm
            key={client === "new" ? "new" : client.id}
            client={client === "new" ? undefined : client}
            close={() => setClient(undefined)}
          />
        ) : (
          <div className="divide-y divide-line">
            {clients.map((row) => (
              <div
                key={row.id}
                className="flex items-center justify-between gap-2 py-2"
              >
                <div className="min-w-0">
                  <span className="block truncate text-meta font-semibold">
                    {row.name}
                  </span>
                  {row.archivedAt && (
                    <span className="text-[12px] text-text-3">Archiviert</span>
                  )}
                </div>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => setClient(row)}
                >
                  Bearbeiten
                </Button>
              </div>
            ))}
            {!clients.length && <Quiet>Noch keine Kunden.</Quiet>}
          </div>
        )}
      </TimeSection>
      <TimeSection title="Stundensätze und Kapazität">
        <div className="grid gap-4 sm:grid-cols-2">
          <div className="space-y-2">
            <ChoiceField
              label="Person"
              value={person}
              onChange={setPerson}
              options={[
                ["", "Person wählen"],
                ...humans.map((row): [string, string] => [
                  row.handle,
                  row.signedIn
                    ? row.name
                    : `${row.name} · noch nicht angemeldet`,
                ]),
              ]}
            />
            {staff && (
              <PersonSettings
                key={staff.id}
                person={staff}
                currency={config.currency}
              />
            )}
          </div>
          <div className="space-y-2">
            <ChoiceField
              label="Projekt"
              value={project}
              onChange={setProject}
              options={[
                ["", "Projekt wählen"],
                ...projects.list.map((row): [string, string] => [
                  row.slug,
                  row.name,
                ]),
              ]}
            />
            {target && <ProjectForm key={target.id} project={target} />}
          </div>
        </div>
      </TimeSection>
    </div>
  );
}
function Workspace({ config }: { config: Settings }) {
  const [rate, setRate] = useState(euro(config.defaultRateCents));
  const [capacity, setCapacity] = useState(String(config.dailyCapacityMinutes));
  const [workdays, setWorkdays] = useState(config.workdays);
  const [round, setRound] = useState(String(config.roundingMinutes));
  const [mode, setMode] = useState(config.roundingMode);
  const [locked, setLocked] = useState(config.lockedUntil ?? "");
  const [requireProject, setRequireProject] = useState(config.requireProject);
  const [needDescription, setNeedDescription] = useState(
    config.requireDescription,
  );
  const [company, setCompany] = useState(config.companyName ?? "");
  const [address, setAddress] = useState(config.companyAddress ?? "");
  const [currency, setCurrency] = useState(config.currency);
  const [error, setError] = useState("");
  const { write, busy } = useTimeWrite();
  return (
    <form
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        void (async () => {
          try {
            setError("");
            await write(
              "time.settings_update",
              {
                currency,
                defaultRateCents: asCents(rate),
                dailyCapacityMinutes: Number(capacity),
                workdays,
                roundingMinutes: asRounding(round),
                roundingMode: mode,
                lockedUntil: locked || null,
                requireProject,
                requireDescription: needDescription,
                companyName: company.trim() || null,
                companyAddress: address.trim() || null,
              },
              "Zeiteinstellungen gespeichert",
            );
          } catch (error) {
            setError(errorText(error));
          }
        })();
      }}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <TextField
          label={`Standardstundensatz (${currency})`}
          value={rate}
          inputMode="decimal"
          onChange={(event) => setRate(event.target.value)}
        />
        <TextField
          label="Währung"
          required
          value={currency}
          pattern="[A-Z]{3}"
          maxLength={3}
          onChange={(event) => setCurrency(event.target.value.toUpperCase())}
        />
        <TextField
          label="Kapazität pro Arbeitstag in Minuten"
          required
          type="number"
          min={0}
          max={1440}
          value={capacity}
          onChange={(event) => setCapacity(event.target.value)}
        />
        <TextField
          label="Zeiten sperren bis"
          type="date"
          value={locked}
          onChange={(event) => setLocked(event.target.value)}
        />
        <ChoiceField
          label="Rundung"
          value={round}
          onChange={setRound}
          options={roundOptions}
        />
        <ChoiceField
          label="Rundungsart"
          value={mode}
          onChange={(value) => setMode(value === "nearest" ? "nearest" : "up")}
          options={[
            ["up", "Aufrunden"],
            ["nearest", "Zum nächsten Schritt"],
          ]}
        />
      </div>
      <fieldset>
        <legend className="text-meta text-text-2">Arbeitstage</legend>
        <div className="flex flex-wrap gap-x-3">
          {days.map((day, index) => (
            <label key={day} className="time-toggle">
              <input
                type="checkbox"
                checked={workdays.includes(index + 1)}
                onChange={(event) =>
                  setWorkdays(
                    event.target.checked
                      ? [...workdays, index + 1]
                      : workdays.filter((value) => value !== index + 1),
                  )
                }
              />{" "}
              {day}
            </label>
          ))}
        </div>
      </fieldset>
      <div className="flex flex-wrap gap-x-3">
        <label className="time-toggle">
          <input
            type="checkbox"
            checked={requireProject}
            onChange={(event) => setRequireProject(event.target.checked)}
          />{" "}
          Projekt erforderlich
        </label>
        <label className="time-toggle">
          <input
            type="checkbox"
            checked={needDescription}
            onChange={(event) => setNeedDescription(event.target.checked)}
          />{" "}
          Beschreibung erforderlich
        </label>
      </div>
      <div className="grid gap-3 sm:grid-cols-2">
        <TextField
          label="Firma auf dem Leistungsnachweis"
          value={company}
          onChange={(event) => setCompany(event.target.value)}
        />
        <NoteField
          label="Firmenadresse"
          value={address}
          onChange={(event) => setAddress(event.target.value)}
        />
      </div>
      <FieldMessage>{error}</FieldMessage>
      <Button variant="primary" type="submit" disabled={busy}>
        Einstellungen speichern
      </Button>
    </form>
  );
}

function ClientForm({ client, close }: { client?: Client; close: () => void }) {
  const [name, setName] = useState(client?.name ?? "");
  const [address, setAddress] = useState(client?.address ?? "");
  const [rounding, setRounding] = useState(
    client?.roundingMinutes == null ? "" : String(client.roundingMinutes),
  );
  const [error, setError] = useState("");
  const { write, busy } = useTimeWrite();
  return (
    <form
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        const input = {
          name,
          address: address || null,
          roundingMinutes: rounding ? asRounding(rounding) : null,
        };
        void (
          client
            ? write(
                "client.update",
                { ...input, client: client.id },
                "Kunde aktualisiert",
              )
            : write("client.create", input, "Kunde hinzugefügt")
        )
          .then(close)
          .catch((error) => setError(errorText(error)));
      }}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <TextField
          label="Name"
          value={name}
          required
          onChange={(event) => setName(event.target.value)}
        />
        <ChoiceField
          label="Rundung"
          value={rounding}
          onChange={setRounding}
          options={[["", "Arbeitsbereich verwenden"], ...roundOptions]}
        />
      </div>
      <NoteField
        label="Rechnungsadresse"
        value={address}
        onChange={(event) => setAddress(event.target.value)}
      />
      <FieldMessage>{error}</FieldMessage>
      <div className="flex flex-wrap gap-2">
        <Button type="submit" variant="primary" disabled={busy}>
          Kunde speichern
        </Button>
        <Button variant="ghost" onClick={close}>
          Abbrechen
        </Button>
        {client && (
          <Button
            variant="ghost"
            disabled={busy}
            onClick={() => {
              void write(
                "client.archive",
                { client: client.id, archived: !client.archivedAt },
                client.archivedAt
                  ? "Kunde wiederhergestellt"
                  : "Kunde archiviert",
              )
                .then(close)
                .catch((error) => setError(errorText(error)));
            }}
          >
            {client.archivedAt ? "Wiederherstellen" : "Archivieren"}
          </Button>
        )}
      </div>
    </form>
  );
}

function PersonSettings({
  person,
  currency,
}: {
  person: Actor;
  currency: string;
}) {
  const [rate, setRate] = useState(euro(person.hourlyRateCents));
  const [cost, setCost] = useState(euro(person.costRateCents));
  const [capacity, setCapacity] = useState(
    person.dailyCapacityMinutes?.toString() ?? "",
  );
  const { write, busy } = useTimeWrite();
  return (
    <form
      className="space-y-2"
      onSubmit={(event) => {
        event.preventDefault();
        void (async () => {
          try {
            await write(
              "actor.update",
              {
                handle: person.handle,
                hourlyRateCents: asCents(rate),
                costRateCents: asCents(cost),
                dailyCapacityMinutes: capacity ? Number(capacity) : null,
              },
              "Person aktualisiert",
            );
          } catch (error) {
            toast.error(errorText(error));
          }
        })();
      }}
    >
      <TextField
        label={`Stundensatz (${currency})`}
        value={rate}
        inputMode="decimal"
        onChange={(event) => setRate(event.target.value)}
      />
      <TextField
        label={`Interne Kosten pro Stunde (${currency})`}
        value={cost}
        inputMode="decimal"
        onChange={(event) => setCost(event.target.value)}
      />
      <TextField
        label="Kapazität in Minuten"
        placeholder="Arbeitsbereich"
        type="number"
        min={0}
        max={1440}
        value={capacity}
        onChange={(event) => setCapacity(event.target.value)}
      />
      <Button type="submit" variant="secondary" disabled={busy}>
        Person speichern
      </Button>
    </form>
  );
}

export function ProjectForm({
  project,
  onDone,
}: {
  project: Project;
  onDone?: () => void;
}) {
  const me = useMe();
  const { config } = useTimeSettings();
  const owner = me.role === "owner";
  const clients =
    useQuery(opQuery("client.list", { archived: true })).data ?? [];
  const [client, setClient] = useState(project.clientId ?? "");
  const [billable, setBillable] = useState(project.billable);
  const [rate, setRate] = useState(euro(project.hourlyRateCents));
  const [budget, setBudget] = useState(
    project.budgetMinutes == null ? "" : decimal(project.budgetMinutes * 60),
  );
  const [error, setError] = useState("");
  const { write, busy } = useTimeWrite();
  return (
    <form
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        void (async () => {
          try {
            setError("");
            const hours = budget.trim().replace(",", ".");
            if (hours && !/^\d+(?:\.\d+)?$/.test(hours))
              throw new Error("Gib das Budget in Stunden ein.");
            await write(
              "project.update",
              {
                slug: project.slug,
                client: client || null,
                billable,
                hourlyRateCents: owner ? asCents(rate) : undefined,
                budgetMinutes: hours ? Math.round(Number(hours) * 60) : null,
              },
              "Projektzeit aktualisiert",
            );
            onDone?.();
          } catch (error) {
            setError(errorText(error));
          }
        })();
      }}
    >
      <ChoiceField
        label="Kunde"
        value={client}
        onChange={setClient}
        options={[
          ["", "Kein Kunde"],
          ...clients.map((row): [string, string] => [row.id, row.name]),
        ]}
      />
      {owner && (
        <TextField
          label={`Stundensatz (${config?.currency ?? "EUR"})`}
          value={rate}
          inputMode="decimal"
          onChange={(event) => setRate(event.target.value)}
        />
      )}
      <TextField
        label="Zeitbudget in Stunden"
        value={budget}
        inputMode="decimal"
        onChange={(event) => setBudget(event.target.value)}
      />
      <label className="time-toggle">
        <input
          type="checkbox"
          checked={billable}
          onChange={(event) => setBillable(event.target.checked)}
        />{" "}
        Neue Einträge sind abrechenbar
      </label>
      <FieldMessage>{error}</FieldMessage>
      <Button type="submit" variant="secondary" disabled={busy}>
        Projekt speichern
      </Button>
    </form>
  );
}

export function ProjectTime({ project }: { project: Project }) {
  const { zone } = useTimeSettings();
  const [open, setOpen] = useState(false);
  const time = useQuery(
    opQuery("time.report", {
      from: "2000-01-01",
      to: localDate(new Date(), zone),
      projects: [project.slug],
      groupBy: ["project"],
      finishedOnly: true,
    }),
  ).data;
  return (
    <div className="mt-3">
      <TimeSection
        title="Projektzeit"
        action={
          <Button
            size="sm"
            variant="ghost"
            icon={<IconSettings size={14} />}
            onClick={() => setOpen(true)}
          >
            Zeiteinstellungen
          </Button>
        }
      >
        <div className="flex flex-wrap justify-between gap-2 text-meta">
          <span className="font-mono text-text">
            {duration(time?.totals.seconds)} Std.
            {project.budgetMinutes != null
              ? ` / ${duration(project.budgetMinutes * 60)} Std.`
              : ""}
          </span>
          {time?.totals.amountCents !== undefined && (
            <span className="font-mono text-text">
              {money(time.totals.amountCents, time.totals.currency)}
            </span>
          )}
        </div>
        {project.budgetMinutes != null && (
          <div className="mt-2">
            <CapacityBar
              seconds={time?.totals.seconds ?? 0}
              capacity={project.budgetMinutes * 60}
            />
          </div>
        )}
        {project.client && (
          <p className="mt-2 text-meta text-text-3">{project.client.name}</p>
        )}
        <ProjectBudgetBadge project={project} />
      </TimeSection>
      <Dialog
        open={open}
        onOpenChange={setOpen}
        title="Zeiteinstellungen des Projekts"
      >
        {open && (
          <div className="p-5">
            <ProjectForm project={project} onDone={() => setOpen(false)} />
          </div>
        )}
      </Dialog>
    </div>
  );
}
