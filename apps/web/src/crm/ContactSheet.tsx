import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { parseNaturalDate } from "@zack/core/parse-date";
import { formatDate, formatMoney, type Language } from "@zack/i18n";
import {
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useId,
  useState,
} from "react";
import { useRights } from "../groups/rights";
import { useLanguage, useT } from "../i18n";
import { useActors } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Sheet, SheetClose } from "../ui/Dialog";
import { Input, Textarea } from "../ui/Input";
import {
  IconArchive,
  IconCalendar,
  IconCheck,
  IconChevron,
  IconClose,
  IconComment,
  IconCopy,
  IconUndo,
} from "../ui/icons";
import { toast } from "../ui/Toast";
import {
  type ContactFields,
  type CrmContact,
  type CrmInteraction,
  type CrmKind,
  type CrmStage,
  contactQuery,
  crmKinds,
  crmStages,
  parseEuros,
  patchCached,
  archiveContact as sendArchive,
  logInteraction as sendLog,
  updateContact as sendUpdate,
} from "./api";

/* ----------------------------------------------------------------- copy -- */

/**
 * The CRM's words in both languages. Kept beside the views (like the chat's)
 * so the area can grow without touching the shared catalogue mid-wave.
 */
export const crmCopy = {
  de: {
    stages: {
      lead: "Lead",
      contacted: "Kontakt",
      meeting: "Meeting",
      proposal: "Angebot",
      won: "Gewonnen",
      lost: "Verloren",
    } satisfies Record<CrmStage, string>,
    kinds: {
      meeting: "Meeting",
      call: "Anruf",
      email: "E-Mail",
      note: "Notiz",
    } satisfies Record<CrmKind, string>,
    all: "Alle Phasen",
    stage: "Phase",
    filter: "Nach Phase filtern",
    search: "Kontakte suchen",
    add: "Kontakt",
    addFirst: "Ersten Kontakt anlegen",
    empty: (project: string) => `Noch keine Kontakte in ${project}.`,
    emptyHint: "Leute, Firmen und Gespräche, die zu diesem Projekt gehören.",
    noMatch: "Kein Kontakt passt dazu.",
    clearFilter: "Filter zurücksetzen",
    pipeline: "Gesamt",
    open: (n: number) => `${n} offen`,
    person: "Kontakt",
    next: "Nächster Schritt",
    last: "Zuletzt",
    value: "Wert",
    owner: "Zuständig",
    meetings: (n: number) => (n === 1 ? "1 Meeting" : `${n} Meetings`),
    noActivity: "Noch nichts eingetragen",
    loadFailed: "Kontakte nicht geladen.",
    retry: "Erneut versuchen",
    newTitle: "Neuer Kontakt",
    name: "Name",
    company: "Firma",
    role: "Rolle",
    email: "E-Mail",
    phone: "Telefon",
    valuePlaceholder: "z. B. 24.500",
    nextPlaceholder: "z. B. Angebot schicken",
    when: "Wann",
    whenPlaceholder: "z. B. Freitag",
    create: "Anlegen",
    openContact: "Öffnen",
    created: (name: string) => `${name} angelegt.`,
    badValue: "Den Betrag verstehe ich nicht.",
    badDate: "Das Datum verstehe ich nicht.",
    saveFailed: "Nicht gespeichert. Prüf die Verbindung.",
    close: "Schließen",
    copied: (what: string) => `${what} kopiert`,
    copy: (what: string) => `${what} kopieren`,
    archive: "Archivieren",
    restore: "Wiederherstellen",
    archived: (name: string) => `${name} archiviert.`,
    restored: (name: string) => `${name} ist zurück.`,
    archivedNote:
      "Archiviert. Stell den Kontakt wieder her, um etwas einzutragen.",
    showArchived: "Archivierte zeigen",
    hideArchived: "Archivierte ausblenden",
    notes: "Notizen",
    notesPlaceholder: "Was man über diesen Kontakt wissen sollte",
    log: "Eintragen",
    logTitle: "Was ist passiert?",
    logPlaceholder: {
      meeting: "z. B. Erstgespräch in der Kanzlei",
      call: "z. B. Rückruf wegen Angebot",
      email: "z. B. Unterlagen geschickt",
      note: "z. B. Budget erst ab März",
    } satisfies Record<CrmKind, string>,
    summary: "Zusammenfassung (optional)",
    linkMeeting: "Mit Meeting verknüpfen",
    noMeeting: "Kein Meeting",
    logged: "Eingetragen.",
    loggedTask: (num: number) => `Eingetragen, Aufgabe Z-${num} erstellt.`,
    activity: "Verlauf",
    noHistory:
      "Noch kein Gespräch eingetragen. Das erste Meeting setzt die Phase auf Meeting.",
    by: (name: string) => `von ${name}`,
    openTask: (num: number) => `Aufgabe Z-${num} öffnen`,
    linkedMeeting: "Meeting",
    dossierLoadFailed: "Kontakt nicht geladen.",
    cli: (slug: string) => `zack crm add --project ${slug}`,
    cliHint: "Oder vom Terminal:",
  },
  en: {
    stages: {
      lead: "Lead",
      contacted: "Contacted",
      meeting: "Meeting",
      proposal: "Proposal",
      won: "Won",
      lost: "Lost",
    } satisfies Record<CrmStage, string>,
    kinds: {
      meeting: "Meeting",
      call: "Call",
      email: "Email",
      note: "Note",
    } satisfies Record<CrmKind, string>,
    all: "All stages",
    stage: "Stage",
    filter: "Filter by stage",
    search: "Search contacts",
    add: "Contact",
    addFirst: "Add the first contact",
    empty: (project: string) => `No contacts in ${project} yet.`,
    emptyHint:
      "People, companies and conversations that belong to this project.",
    noMatch: "No contact matches.",
    clearFilter: "Clear filter",
    pipeline: "Total",
    open: (n: number) => `${n} open`,
    person: "Contact",
    next: "Next step",
    last: "Last activity",
    value: "Value",
    owner: "Owner",
    meetings: (n: number) => (n === 1 ? "1 meeting" : `${n} meetings`),
    noActivity: "Nothing logged yet",
    loadFailed: "Contacts didn't load.",
    retry: "Try again",
    newTitle: "New contact",
    name: "Name",
    company: "Company",
    role: "Role",
    email: "Email",
    phone: "Phone",
    valuePlaceholder: "e.g. 24,500",
    nextPlaceholder: "e.g. Send the proposal",
    when: "When",
    whenPlaceholder: "e.g. Friday",
    create: "Add",
    openContact: "Open",
    created: (name: string) => `${name} added.`,
    badValue: "I don't understand that amount.",
    badDate: "I don't understand that date.",
    saveFailed: "Not saved. Check the connection.",
    close: "Close",
    copied: (what: string) => `${what} copied`,
    copy: (what: string) => `Copy ${what.toLowerCase()}`,
    archive: "Archive",
    restore: "Restore",
    archived: (name: string) => `${name} archived.`,
    restored: (name: string) => `${name} is back.`,
    archivedNote: "Archived. Restore the contact to log anything.",
    showArchived: "Show archived",
    hideArchived: "Hide archived",
    notes: "Notes",
    notesPlaceholder: "What someone should know about this contact",
    log: "Log",
    logTitle: "What happened?",
    logPlaceholder: {
      meeting: "e.g. First meeting at their office",
      call: "e.g. Call back about the proposal",
      email: "e.g. Sent the documents",
      note: "e.g. Budget only from March",
    } satisfies Record<CrmKind, string>,
    summary: "Summary (optional)",
    linkMeeting: "Link a meeting",
    noMeeting: "No meeting",
    logged: "Logged.",
    loggedTask: (num: number) => `Logged, task Z-${num} created.`,
    activity: "Activity",
    noHistory:
      "Nothing logged yet. The first meeting moves the stage to Meeting.",
    by: (name: string) => `by ${name}`,
    openTask: (num: number) => `Open task Z-${num}`,
    linkedMeeting: "Meeting",
    dossierLoadFailed: "Contact didn't load.",
    cli: (slug: string) => `zack crm add --project ${slug}`,
    cliHint: "Or from the terminal:",
  },
} as const;
export type CrmCopy = (typeof crmCopy)[keyof typeof crmCopy];

export function useCrmCopy(): CrmCopy {
  return crmCopy[useLanguage() === "en" ? "en" : "de"];
}

/* -------------------------------------------------------------- helpers -- */

const zone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;

/**
 * A typed day ("Freitag", "12.1.", "next week", "2027-01-15") as YYYY-MM-DD;
 * empty is null, anything unreadable is undefined.
 */
export function parseDay(
  text: string,
  language: Language,
  now = new Date(),
): string | null | undefined {
  const raw = text.trim();
  if (!raw) return null;
  if (/^\d{4}-\d{2}-\d{2}$/.test(raw)) return raw;
  const { match } = parseNaturalDate(raw, {
    locale: language === "en" ? "en" : "de",
    tz: zone(),
    now,
    dateOnly: true,
  });
  return match?.kind === "date" && match.date ? match.date : undefined;
}

/** A due day as people say it: "Fr., 9. Jan." and the year only when it differs. */
export function dayText(day: string, language: Language) {
  const date = new Date(`${day}T12:00:00`);
  return formatDate(language, date, {
    weekday: "short",
    day: "numeric",
    month: "short",
    ...(date.getFullYear() !== new Date().getFullYear() && {
      year: "numeric",
    }),
  });
}

export const money = (language: Language, cents: number) =>
  formatMoney(language, cents).replace(/[.,]00(?=\D*$)/, "");

/** Today as YYYY-MM-DD on this device. */
export const today = () => {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
};

/* ---------------------------------------------------------------- stage -- */

/**
 * One quiet dot per stage: hollow for a lead, grey once in touch, Strom while
 * it is moving (meeting, proposal), Minze when won, faint when lost. No
 * rainbow: the stage name carries the meaning, the dot only helps scanning.
 */
const dots: Record<CrmStage, string> = {
  lead: "shadow-[inset_0_0_0_1.5px_var(--color-text-3)]",
  contacted: "bg-text-3",
  meeting: "bg-strom/65",
  proposal:
    "bg-strom shadow-[0_0_0_2.5px_rgb(from_var(--color-strom)_r_g_b/0.22)]",
  won: "bg-minze",
  lost: "bg-text-3/45",
};

export function StageDot({
  stage,
  className,
}: {
  stage: CrmStage;
  className?: string;
}) {
  return (
    <span
      aria-hidden="true"
      className={cx(
        "inline-block size-2 shrink-0 rounded-full",
        dots[stage],
        className,
      )}
    />
  );
}

/**
 * The stage as one native select with its dot: one click, every keyboard
 * and screen reader knows it, and the menu is the system's own.
 */
export function StageSelect({
  value,
  onChange,
  label,
  size = "sm",
  plain = false,
  className,
}: {
  value: CrmStage;
  /** Without it the stage is only shown. */
  onChange?: (stage: CrmStage) => void;
  label: string;
  size?: "sm" | "md";
  /** In a table: dot and word on the column's edge, a field once it is used. */
  plain?: boolean;
  className?: string;
}) {
  const copy = useCrmCopy();
  return (
    <span
      className={cx(
        "relative inline-flex min-w-0 items-center gap-2 rounded-full px-2.5 text-text transition-[background-color,box-shadow] duration-150 ease-out has-focus-visible:shadow-[inset_0_0_0_1.5px_var(--color-strom)]",
        onChange && "cursor-pointer hover-fine:bg-fill-2",
        !plain && "bg-fill-1 shadow-[inset_0_0_0_1px_var(--color-line)]",
        size === "sm"
          ? "h-[28px] text-meta pointer-coarse:h-10"
          : "h-9 text-[14.5px]",
        className,
      )}
    >
      <StageDot stage={value} />
      <span aria-hidden="true" className="min-w-0 truncate">
        {copy.stages[value]}
      </span>
      <IconChevron
        size={12}
        className={cx(
          "shrink-0 rotate-90 text-text-3",
          size === "md" && "ml-auto",
          plain && "pointer-fine:not-group-hover:opacity-0",
          !onChange && "hidden",
        )}
      />
      {/* The system's own menu, over the label. 16 px keeps iOS from zooming. */}
      <select
        aria-label={label}
        value={value}
        disabled={!onChange}
        onChange={(event) => onChange?.(event.target.value as CrmStage)}
        onClick={(event) => event.stopPropagation()}
        className="absolute inset-0 size-full cursor-pointer appearance-none disabled:cursor-default text-[16px] opacity-0"
      >
        {crmStages.map((stage) => (
          <option key={stage} value={stage}>
            {copy.stages[stage]}
          </option>
        ))}
      </select>
    </span>
  );
}

/* --------------------------------------------------------- mutations ---- */

/** A contact change that shows at once and rolls back if the server says no. */
export function useUpdateContact() {
  const client = useQueryClient();
  const copy = useCrmCopy();
  const t = useT();
  return useMutation({
    mutationFn: ({
      id,
      patch,
    }: {
      id: string;
      patch: Partial<ContactFields>;
    }) => sendUpdate(id, patch),
    onMutate: async ({ id, patch }) => {
      await client.cancelQueries({ queryKey: ["crm"] });
      const lists = client.getQueriesData({ queryKey: ["crm"] });
      const { owner: _owner, ...shown } = patch;
      let task: number | null = null;
      patchCached(client, id, (contact) => {
        task = contact.nextStepTask;
        return { ...contact, ...shown };
      });
      return { lists, task };
    },
    onError: (_error, _input, context) => {
      for (const [key, data] of context?.lists ?? [])
        client.setQueryData(key, data);
      toast.error(copy.saveFailed);
    },
    onSuccess: (contact, _input, { task }) => {
      patchCached(client, contact.id, () => contact);
      if (contact.nextStepTask && contact.nextStepTask !== task)
        toast(t("crm.taskCreated", { num: contact.nextStepTask }));
    },
    onSettled: () => client.invalidateQueries({ queryKey: ["crm"] }),
  });
}

/* ----------------------------------------------------------- the sheet -- */

/**
 * A contact's dossier: who they are, where they stand, what comes next, and
 * everything that happened with them. The composer at its heart logs a
 * meeting, call, mail or note in one go, and what comes next.
 */
export function ContactSheet({
  contactId,
  preview,
  onClose,
}: {
  contactId: string | null;
  /** The row's data, so the first frame already shows the person. */
  preview?: CrmContact;
  onClose: () => void;
}) {
  const copy = useCrmCopy();
  const [shown, setShown] = useState(contactId);
  useEffect(() => {
    if (contactId) setShown(contactId);
  }, [contactId]);
  return (
    <Sheet
      open={contactId !== null}
      onOpenChange={(open) => !open && onClose()}
      onClosed={() => setShown(null)}
      title={preview?.name ?? copy.add}
    >
      {shown && (
        <Dossier key={shown} id={shown} preview={preview} onClose={onClose} />
      )}
    </Sheet>
  );
}

function Dossier({
  id,
  preview,
  onClose,
}: {
  id: string;
  preview?: CrmContact;
  onClose: () => void;
}) {
  const copy = useCrmCopy();
  const t = useT();
  const language = useLanguage();
  const client = useQueryClient();
  const query = useQuery(contactQuery(id));
  const contact =
    query.data?.contact ?? (preview?.id === id ? preview : undefined);
  const { mayEdit } = useRights();
  const update = useUpdateContact();
  const archive = useMutation({
    mutationFn: (archived: boolean) => sendArchive(id, archived),
    onSuccess: (next) => {
      patchCached(client, id, () => next);
      void client.invalidateQueries({ queryKey: ["crm"] });
      toast(
        next.archivedAt ? copy.archived(next.name) : copy.restored(next.name),
      );
      if (next.archivedAt) onClose();
    },
    onError: () => toast.error(copy.saveFailed),
  });

  if (!contact)
    return (
      <div className="flex flex-1 flex-col">
        <Bar onRetry={query.isError ? () => void query.refetch() : undefined} />
        {query.isError && (
          <p className="px-6 py-10 text-center text-body text-text-2">
            {copy.dossierLoadFailed}
          </p>
        )}
      </div>
    );

  const save = (patch: Partial<ContactFields>) =>
    update.mutate({ id: contact.id, patch });
  const subtitle = [contact.role, contact.company].filter(Boolean).join(" · ");
  const archived = contact.archivedAt !== null;
  const editable = mayEdit(contact.projectId);
  /** Something can be planned and logged: only then the panel says how. */
  const open = editable && !archived;

  return (
    <>
      <Bar
        actions={
          editable && (
            <Button
              variant="ghost"
              size="sm"
              icon={archived ? <IconUndo /> : <IconArchive />}
              disabled={archive.isPending}
              onClick={() => archive.mutate(!archived)}
            >
              {archived ? copy.restore : copy.archive}
            </Button>
          )
        }
      />
      <div className="scroll-fade flex min-h-0 flex-1 flex-col overflow-y-auto overscroll-contain pb-10">
        <header className="px-6 pt-1 pb-5 max-sm:px-5">
          <h2 className="text-panel leading-tight font-semibold text-balance text-text wrap-anywhere">
            {contact.name}
          </h2>
          {subtitle && (
            <p className="mt-1 text-body text-text-2 wrap-anywhere">
              {subtitle}
            </p>
          )}
          <div className="mt-4 flex flex-wrap items-center gap-2">
            <StageSelect
              size="md"
              label={copy.stage}
              value={contact.stage}
              onChange={editable ? (stage) => save({ stage }) : undefined}
            />
            {contact.email && (
              <CopyChip label={copy.email} value={contact.email} />
            )}
            {contact.phone && (
              <CopyChip label={copy.phone} value={contact.phone} />
            )}
          </div>
        </header>

        <section className="mx-6 grid gap-x-3 gap-y-3 border-t border-line pt-5 max-sm:mx-5 sm:grid-cols-[minmax(0,1fr)_9.5rem]">
          <fieldset disabled={!editable} className="contents">
            <InlineField
              label={copy.next}
              value={contact.nextStep ?? ""}
              placeholder={open ? copy.nextPlaceholder : undefined}
              disabled={archived}
              onSave={(text) => save({ nextStep: text || null })}
              aside={
                contact.nextStepTask ? (
                  <OpenTask num={contact.nextStepTask} />
                ) : (
                  contact.nextStep &&
                  !archived && (
                    <button
                      type="button"
                      disabled={update.isPending}
                      onClick={() => save({ nextStep: contact.nextStep })}
                      className={asideLink}
                    >
                      {t("crm.stepToTask")}
                    </button>
                  )
                )
              }
            />
            <DayField
              label={copy.when}
              value={contact.nextStepOn}
              disabled={archived}
              examples={open}
              onSave={(nextStepOn) => save({ nextStepOn })}
            />
            <ValueField
              label={copy.value}
              cents={contact.valueCents}
              examples={editable}
              onSave={(valueCents) => save({ valueCents })}
            />
            <InlineField
              label={copy.email}
              type="email"
              value={contact.email ?? ""}
              onSave={(text) => save({ email: text || null })}
            />
            <InlineField
              label={copy.company}
              value={contact.company ?? ""}
              onSave={(text) => save({ company: text || null })}
            />
            <InlineField
              label={copy.phone}
              type="tel"
              value={contact.phone ?? ""}
              onSave={(text) => save({ phone: text || null })}
            />
            <NotesField
              value={contact.notes ?? ""}
              examples={editable}
              onSave={(text) => save({ notes: text || null })}
            />
          </fieldset>
        </section>

        <section className="mx-6 mt-6 max-sm:mx-5">
          {archived ? (
            <p className="rounded-[14px] bg-fill-1 px-4 py-3 text-meta text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)]">
              {copy.archivedNote}
            </p>
          ) : (
            editable && (
              <LogComposer
                contact={contact}
                meetings={query.data?.meetings ?? []}
              />
            )
          )}
        </section>

        <section
          className="mx-6 mt-8 max-sm:mx-5"
          aria-labelledby={`${id}-activity`}
        >
          <h3
            id={`${id}-activity`}
            className="mb-3 text-meta font-medium text-text-2"
          >
            {copy.activity}
          </h3>
          {query.data ? (
            <History
              items={query.data.interactions}
              language={language}
              open={open}
            />
          ) : (
            <div className="h-16 animate-pulse rounded-[14px] bg-fill-1 motion-reduce:animate-none" />
          )}
        </section>
      </div>
    </>
  );
}

function Bar({
  actions,
  onRetry,
}: {
  actions?: ReactNode;
  onRetry?: () => void;
}) {
  const copy = useCrmCopy();
  return (
    <div className="flex min-h-[60px] shrink-0 items-center gap-1 pr-4 pl-5 max-sm:min-h-14 max-sm:pr-3">
      {onRetry && (
        <Button variant="ghost" size="sm" onClick={onRetry}>
          {copy.retry}
        </Button>
      )}
      <div className="ml-auto flex items-center gap-0.5">
        {actions}
        <SheetClose
          render={
            <Button
              variant="ghost"
              square
              aria-label={copy.close}
              className="-mr-1 max-sm:size-11 pointer-coarse:size-11"
              icon={<IconClose />}
            />
          }
        />
      </div>
    </div>
  );
}

function CopyChip({ label, value }: { label: string; value: string }) {
  const copy = useCrmCopy();
  const [done, setDone] = useState(false);
  useEffect(() => {
    if (!done) return;
    const timer = setTimeout(() => setDone(false), 1400);
    return () => clearTimeout(timer);
  }, [done]);
  return (
    <button
      type="button"
      title={copy.copy(label)}
      aria-label={`${copy.copy(label)}: ${value}`}
      onClick={() =>
        void navigator.clipboard?.writeText(value).then(() => {
          setDone(true);
          toast(copy.copied(label));
        })
      }
      className="press inline-flex h-9 max-w-full min-w-0 items-center gap-2 rounded-full bg-fill-1 pr-3 pl-3.5 text-meta text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] outline-none transition-[background-color,color] duration-150 ease-out hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid"
    >
      <span className="truncate">{value}</span>
      <span className="shrink-0 text-text-3" aria-hidden="true">
        {done ? <IconCheck /> : <IconCopy />}
      </span>
    </button>
  );
}

const label = "mb-1 block text-[12.5px] font-medium text-text-3";
const asideLink =
  "press relative rounded-[4px] pointer-coarse:after:absolute pointer-coarse:after:-inset-x-2 pointer-coarse:after:-top-5 pointer-coarse:after:-bottom-1 text-[12.5px] font-medium text-text-2 underline-offset-4 outline-none hover-fine:text-text hover-fine:underline focus-visible:outline-solid";
const quiet =
  "h-10 rounded-[12px] bg-transparent px-3 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:bg-fill-1";

/** A field that saves when you leave it or press Enter; Esc puts it back. */
function InlineField({
  label: name,
  value,
  placeholder,
  type = "text",
  disabled,
  aside,
  onSave,
}: {
  label: string;
  value: string;
  placeholder?: string;
  type?: string;
  disabled?: boolean;
  /** A small link at the end of the label's line. */
  aside?: ReactNode;
  onSave: (value: string) => void;
}) {
  const id = useId();
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const commit = () => {
    const next = text.trim();
    if (next !== value) onSave(next);
  };
  return (
    <div>
      <div className="flex items-baseline justify-between gap-3">
        <label htmlFor={id} className={label}>
          {name}
        </label>
        {aside}
      </div>
      <Input
        id={id}
        type={type}
        value={text}
        disabled={disabled}
        placeholder={placeholder}
        onChange={(event) => setText(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
          if (event.key === "Escape" && text !== value) {
            event.stopPropagation();
            setText(value);
          }
        }}
        className={quiet}
      />
    </div>
  );
}

function DayField({
  label: name,
  value,
  disabled,
  examples,
  onSave,
}: {
  label: string;
  value: string | null;
  disabled?: boolean;
  examples: boolean;
  onSave: (day: string | null) => void;
}) {
  const copy = useCrmCopy();
  const language = useLanguage();
  const id = useId();
  const shown = value ? dayText(value, language) : "";
  const [text, setText] = useState(shown);
  const [invalid, setInvalid] = useState(false);
  useEffect(() => setText(shown), [shown]);
  const commit = () => {
    if (text.trim() === shown) return setInvalid(false);
    const day = parseDay(text, language);
    if (day === undefined) return setInvalid(true);
    setInvalid(false);
    if (day !== value) onSave(day);
  };
  return (
    <div>
      <label htmlFor={id} className={label}>
        {name}
      </label>
      <Input
        id={id}
        value={text}
        disabled={disabled}
        placeholder={examples ? copy.whenPlaceholder : undefined}
        aria-invalid={invalid || undefined}
        title={invalid ? copy.badDate : undefined}
        onChange={(event) => setText(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
        }}
        className={cx(quiet, "tabular-nums")}
      />
    </div>
  );
}

function ValueField({
  label: name,
  cents,
  examples,
  onSave,
}: {
  label: string;
  cents: number | null;
  examples: boolean;
  onSave: (cents: number | null) => void;
}) {
  const copy = useCrmCopy();
  const language = useLanguage();
  const id = useId();
  const shown = cents === null ? "" : money(language, cents);
  const [text, setText] = useState(shown);
  const [invalid, setInvalid] = useState(false);
  useEffect(() => setText(shown), [shown]);
  const commit = () => {
    if (text.trim() === shown) return setInvalid(false);
    const next = parseEuros(text);
    if (next === undefined) return setInvalid(true);
    setInvalid(false);
    if (next !== cents) onSave(next);
  };
  return (
    <div>
      <label htmlFor={id} className={label}>
        {name}
      </label>
      <Input
        id={id}
        inputMode="decimal"
        value={text}
        placeholder={examples ? copy.valuePlaceholder : undefined}
        aria-invalid={invalid || undefined}
        title={invalid ? copy.badValue : undefined}
        onChange={(event) => setText(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
        }}
        className={cx(quiet, "tabular-nums")}
      />
    </div>
  );
}

function NotesField({
  value,
  examples,
  onSave,
}: {
  value: string;
  examples: boolean;
  onSave: (value: string) => void;
}) {
  const copy = useCrmCopy();
  const id = useId();
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  return (
    <div className="sm:col-span-2">
      <label htmlFor={id} className={label}>
        {copy.notes}
      </label>
      <Textarea
        id={id}
        rows={2}
        value={text}
        placeholder={examples ? copy.notesPlaceholder : undefined}
        onChange={(event) => setText(event.target.value)}
        onBlur={() => text.trim() !== value && onSave(text.trim())}
        className="min-h-20 resize-none rounded-[12px] bg-transparent px-3 py-2.5 shadow-[inset_0_0_0_1px_var(--color-line)] hover-fine:bg-fill-1"
      />
    </div>
  );
}

/* ------------------------------------------------------------ composer -- */

function LogComposer({
  contact,
  meetings,
}: {
  contact: CrmContact;
  meetings: { id: string; title: string; startedAt: string | null }[];
}) {
  const copy = useCrmCopy();
  const language = useLanguage();
  const client = useQueryClient();
  const ids = useId();
  const [kind, setKind] = useState<CrmKind>("meeting");
  const [title, setTitle] = useState("");
  const [summary, setSummary] = useState("");
  const [meetingId, setMeetingId] = useState("");
  const [step, setStep] = useState("");
  const [when, setWhen] = useState("");
  const day = parseDay(when, language);

  const log = useMutation({
    mutationFn: sendLog,
    onSuccess: (result) => {
      setTitle("");
      setSummary("");
      setMeetingId("");
      setStep("");
      setWhen("");
      toast(result.task ? copy.loggedTask(result.task.num) : copy.logged);
      void client.invalidateQueries({ queryKey: ["crm"] });
      if (result.task) void client.invalidateQueries({ queryKey: ["op"] });
    },
    onError: () => toast.error(copy.saveFailed),
  });

  const ready =
    title.trim() !== "" &&
    day !== undefined &&
    (!day || step.trim() !== "" || contact.nextStep !== null) &&
    !log.isPending;
  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    if (!ready) return;
    log.mutate({
      contactId: contact.id,
      kind,
      title: title.trim(),
      summary: summary.trim() || undefined,
      meetingId: kind === "meeting" && meetingId ? meetingId : undefined,
      nextStep: step.trim() || undefined,
      nextStepOn: day ?? undefined,
    });
  };
  const submitOnModEnter = (event: KeyboardEvent) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) submit();
  };

  return (
    <form
      onSubmit={submit}
      className="glass-tile flex flex-col gap-3 rounded-[18px] p-3.5 shadow-[inset_0_0_0_1px_var(--color-line)]"
    >
      {/* biome-ignore lint/a11y/useSemanticElements: a segmented control of buttons. */}
      <div
        role="group"
        aria-label={copy.logTitle}
        className="segmented w-full max-w-full overflow-x-auto no-scrollbar"
      >
        {crmKinds.map((value) => (
          <button
            key={value}
            type="button"
            aria-pressed={kind === value}
            onClick={() => setKind(value)}
            className="segment flex-1 justify-center px-3 text-meta outline-none focus-visible:outline-solid"
          >
            {copy.kinds[value]}
          </button>
        ))}
      </div>
      <label htmlFor={`${ids}-title`} className="sr-only">
        {copy.logTitle}
      </label>
      <Input
        id={`${ids}-title`}
        value={title}
        placeholder={copy.logPlaceholder[kind]}
        onChange={(event) => setTitle(event.target.value)}
        className="h-10 rounded-[12px]"
      />
      <label htmlFor={`${ids}-summary`} className="sr-only">
        {copy.summary}
      </label>
      <Textarea
        id={`${ids}-summary`}
        rows={2}
        value={summary}
        placeholder={copy.summary}
        onChange={(event) => setSummary(event.target.value)}
        onKeyDown={submitOnModEnter}
        className="min-h-[68px] resize-none rounded-[12px] px-3 py-2.5"
      />
      {kind === "meeting" && meetings.length > 0 && (
        <label className="flex items-center gap-2.5">
          <span className="shrink-0 text-meta text-text-3">
            <IconCalendar />
          </span>
          <span className="sr-only">{copy.linkMeeting}</span>
          <select
            value={meetingId}
            onChange={(event) => setMeetingId(event.target.value)}
            className="select-field well h-10 min-w-0 flex-1 truncate rounded-[12px] pl-3 text-meta text-text"
          >
            <option value="">{copy.noMeeting}</option>
            {meetings.map((meeting) => (
              <option key={meeting.id} value={meeting.id}>
                {meeting.startedAt
                  ? `${formatDate(language, meeting.startedAt, { day: "numeric", month: "short" })} · ${meeting.title}`
                  : meeting.title}
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="grid gap-2 sm:grid-cols-[minmax(0,1fr)_8.5rem]">
        <div>
          <label htmlFor={`${ids}-step`} className={label}>
            {copy.next}
          </label>
          <Input
            id={`${ids}-step`}
            value={step}
            placeholder={copy.nextPlaceholder}
            onChange={(event) => setStep(event.target.value)}
            className="h-10 rounded-[12px]"
          />
        </div>
        <div>
          <label htmlFor={`${ids}-when`} className={label}>
            {copy.when}
          </label>
          <Input
            id={`${ids}-when`}
            value={when}
            placeholder={copy.whenPlaceholder}
            aria-invalid={day === undefined || undefined}
            title={day === undefined ? copy.badDate : undefined}
            onChange={(event) => setWhen(event.target.value)}
            className="h-10 rounded-[12px] tabular-nums"
          />
          {day && (
            <p className="mt-1 text-[12.5px] text-text-3 tabular-nums">
              {dayText(day, language)}
            </p>
          )}
        </div>
      </div>
      <div className="flex items-center justify-end gap-2 pt-0.5">
        <Button
          type="submit"
          variant="primary"
          size="sm"
          disabled={!ready}
          icon={<IconComment />}
        >
          {copy.log}
        </Button>
      </div>
    </form>
  );
}

/* ------------------------------------------------------------- history -- */

/** A task of this contact's; opening it leaves the contact. */
function OpenTask({ num }: { num: number }) {
  const copy = useCrmCopy();
  return (
    <Link
      to="."
      search={(previous) => ({ ...previous, kontakt: undefined, t: num })}
      aria-label={copy.openTask(num)}
      className={cx(asideLink, "font-mono")}
    >
      Z-{num}
    </Link>
  );
}

const kindMark: Record<CrmKind, string> = {
  meeting: "bg-strom/70",
  call: "bg-text-2",
  email: "bg-text-3",
  note: "shadow-[inset_0_0_0_1.5px_var(--color-text-3)]",
};

function History({
  items,
  language,
  open,
}: {
  items: CrmInteraction[];
  language: Language;
  open: boolean;
}) {
  const copy = useCrmCopy();
  const { byHandle } = useActors();
  if (!items.length)
    return (
      <p className="text-meta text-pretty text-text-3">
        {open ? copy.noHistory : copy.noActivity}
      </p>
    );
  return (
    <ol className="relative flex flex-col">
      {items.map((item, index) => {
        const author = item.author?.handle
          ? byHandle.get(item.author.handle)
          : undefined;
        return (
          <li key={item.id} className="relative flex gap-3 pb-5 last:pb-0">
            {index < items.length - 1 && (
              <span
                aria-hidden="true"
                className="absolute top-4 bottom-0 left-[3.5px] w-px bg-line"
              />
            )}
            <span
              aria-hidden="true"
              className={cx(
                "mt-[7px] size-2 shrink-0 rounded-full",
                kindMark[item.kind],
              )}
            />
            <div className="min-w-0 flex-1">
              <p className="flex flex-wrap items-baseline gap-x-2 text-meta text-text-3">
                <span className="font-medium text-text-2">
                  {copy.kinds[item.kind]}
                </span>
                <time
                  dateTime={item.occurredAt}
                  title={formatDate(language, item.occurredAt, {
                    dateStyle: "medium",
                    timeStyle: "short",
                  })}
                  className="tabular-nums"
                >
                  {timeAgo(item.occurredAt, undefined, language)}
                </time>
                {item.author?.name && (
                  <span className="inline-flex items-center gap-1.5">
                    {author && <Avatar actor={author} size="xs" />}
                    <span className="truncate">{item.author.name}</span>
                  </span>
                )}
              </p>
              <p className="mt-0.5 text-body font-medium text-text wrap-anywhere">
                {item.title}
              </p>
              {item.summary && (
                <p className="mt-1 text-body whitespace-pre-wrap text-text-2 wrap-anywhere">
                  {item.summary}
                </p>
              )}
              {(item.taskNum !== null || item.meetingTitle) && (
                <div className="mt-2 flex flex-wrap items-center gap-1.5">
                  {item.taskNum !== null && <OpenTask num={item.taskNum} />}
                  {item.meetingTitle && (
                    <span className="inline-flex h-[26px] max-w-full items-center gap-1.5 rounded-full bg-fill-1 px-2.5 text-[12.5px] text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)]">
                      <IconCalendar />
                      <span className="truncate">{item.meetingTitle}</span>
                    </span>
                  )}
                </div>
              )}
            </div>
          </li>
        );
      })}
    </ol>
  );
}
