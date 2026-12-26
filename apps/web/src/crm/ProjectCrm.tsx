import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { Language } from "@zack/i18n";
import {
  type ComponentProps,
  type FormEvent,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { MarkedTitle, useNewNotes } from "../drafts/NoteText";
import { useRights } from "../groups/rights";
import { useLanguage } from "../i18n";
import { useActors, useMe } from "../shell/data";
import { type Project, timeAgo } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { Input } from "../ui/Input";
import { IconCheck, IconChevron, IconPlus, IconSearch } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { barChip, barChipIdle, barChipOn } from "../ui/Toolbar";
import {
  type CrmContact,
  type CrmStage,
  contactsQuery,
  createContact,
  crmStages,
  matchesSearch,
  parseEuros,
} from "./api";
import {
  ContactSheet,
  type CrmCopy,
  dayText,
  money,
  parseDay,
  StageDot,
  StageSelect,
  today,
  useCrmCopy,
  useUpdateContact,
} from "./ContactSheet";

/**
 * A project's people and companies: where each one stands, what comes next
 * and what happened last. One toolbar row, one row per contact below, on the
 * page column's own edges; a row opens the contact's dossier.
 */
export function ProjectCrm({
  project,
  selected,
  onSelect,
}: {
  project: Project;
  /** The open contact (`?kontakt=`), so a task can lead to it. */
  selected: string | null;
  onSelect: (id: string | null) => void;
}) {
  const copy = useCrmCopy();
  const language = useLanguage();
  const [stage, setStage] = useState<CrmStage | "all">("all");
  const [search, setSearch] = useState("");
  const [archived, setArchived] = useState(false);
  const [creating, setCreating] = useState(false);
  const query = useQuery(contactsQuery(project.slug, archived));
  const canAdd = useRights().mayEdit(project.slug);
  const contacts = query.data?.contacts ?? [];
  const pipeline = query.data?.pipeline;

  const rows = useMemo(
    () =>
      sortContacts(
        contacts.filter(
          (c) =>
            (stage === "all" || c.stage === stage) && matchesSearch(c, search),
        ),
      ),
    [contacts, stage, search],
  );
  const preview = contacts.find((c) => c.id === selected);

  if (query.isError && !query.data)
    return (
      <div className="flex min-h-48 flex-col items-center justify-center gap-3 text-center">
        <p className="text-body text-text-2">{copy.loadFailed}</p>
        <Button size="sm" onClick={() => void query.refetch()}>
          {copy.retry}
        </Button>
      </div>
    );

  const filtered = stage !== "all" || search !== "";
  const searching = contacts.length > SEARCH_FROM || search !== "";
  const empty = query.data && contacts.length === 0 && !archived;
  return (
    <section aria-label="CRM" className="max-w-[760px] min-w-0">
      {empty ? (
        <EmptyCrm
          project={project}
          copy={copy}
          onAdd={canAdd ? () => setCreating(true) : undefined}
        />
      ) : (
        <>
          <div className="mb-4 flex items-center gap-2">
            <StageFilter
              value={stage}
              onChange={setStage}
              counts={pipeline?.byStage}
              total={contacts.length}
              copy={copy}
            />
            {/* The total of all contacts; beside a filter it would read as theirs. */}
            {pipeline && pipeline.totalValueCents > 0 && !filtered && (
              <p
                className="px-1 text-meta whitespace-nowrap text-text-2 max-sm:px-0"
                title={copy.open(pipeline.openCount)}
              >
                <span>{copy.pipeline} </span>
                <span className="font-semibold text-text tabular-nums">
                  {money(language, pipeline.totalValueCents)}
                </span>
              </p>
            )}
            {searching && (
              <SearchField value={search} onChange={setSearch} copy={copy} />
            )}
            {canAdd && (
              <Button
                variant="primary"
                icon={<IconPlus />}
                onClick={() => setCreating(true)}
                aria-label={copy.newTitle}
                className="ml-auto h-bar max-sm:px-3.5"
              >
                <span className={cx(searching && "max-sm:hidden")}>
                  {copy.add}
                </span>
              </Button>
            )}
          </div>
          <ContactTable
            rows={rows}
            loading={!query.data}
            copy={copy}
            language={language}
            onOpen={onSelect}
            onClear={
              filtered
                ? () => {
                    setStage("all");
                    setSearch("");
                  }
                : undefined
            }
          />
          {query.data && (
            <div className="border-t border-line pt-1.5">
              <Button
                variant="ghost"
                size="sm"
                aria-pressed={archived}
                onClick={() => setArchived((v) => !v)}
                className="-ml-3 text-text-2"
              >
                {archived ? copy.hideArchived : copy.showArchived}
              </Button>
            </div>
          )}
        </>
      )}
      <CreateContact
        open={creating}
        onOpenChange={setCreating}
        project={project}
        onOpen={onSelect}
      />
      <ContactSheet
        contactId={selected}
        preview={preview}
        onClose={() => onSelect(null)}
      />
    </section>
  );
}

/**
 * What needs doing first: open contacts by their next date (none last), then
 * name; won and lost below. A stage change does not make a row jump.
 */
export function sortContacts(contacts: CrmContact[]) {
  const closed = (c: CrmContact) =>
    c.stage === "won" || c.stage === "lost" ? 1 : 0;
  return [...contacts].sort(
    (a, b) =>
      Number(a.archivedAt !== null) - Number(b.archivedAt !== null) ||
      closed(a) - closed(b) ||
      (a.nextStepOn ?? "9999").localeCompare(b.nextStepOn ?? "9999") ||
      a.name.localeCompare(b.name),
  );
}

/* ------------------------------------------------------------- toolbar -- */

/** Fewer contacts than this are read faster than searched. */
const SEARCH_FROM = 7;

/** The stage to look at: one menu that lists only stages someone is in. */
function StageFilter({
  value,
  onChange,
  counts,
  total,
  copy,
}: {
  value: CrmStage | "all";
  onChange: (stage: CrmStage | "all") => void;
  counts?: Record<CrmStage, number>;
  total: number;
  copy: CrmCopy;
}) {
  const shown = crmStages.filter(
    (stage) => stage === value || (counts?.[stage] ?? 0) > 0,
  );
  return (
    <Menu
      align="start"
      label={copy.filter}
      trigger={
        <button
          type="button"
          className={cx(
            barChip,
            value === "all" ? barChipIdle : barChipOn,
            "pr-3",
          )}
        >
          {value !== "all" && <StageDot stage={value} />}
          {value === "all" ? copy.all : copy.stages[value]}
          <IconChevron size={12} className="shrink-0 rotate-90 opacity-60" />
        </button>
      }
      items={[
        {
          label: copy.all,
          icon: value === "all" ? <IconCheck size={14} /> : undefined,
          count: total,
          onSelect: () => onChange("all"),
        },
        ...shown.map((stage) => ({
          label: copy.stages[stage],
          icon:
            value === stage ? (
              <IconCheck size={14} />
            ) : (
              <StageDot stage={stage} />
            ),
          count: counts?.[stage] ?? 0,
          onSelect: () => onChange(stage),
        })),
      ]}
    />
  );
}

function SearchField({
  value,
  onChange,
  copy,
}: {
  value: string;
  onChange: (value: string) => void;
  copy: CrmCopy;
}) {
  return (
    <div className="relative min-w-0 flex-1 sm:max-w-60">
      <span
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-text-3"
      >
        <IconSearch />
      </span>
      <Input
        type="search"
        aria-label={copy.search}
        value={value}
        placeholder={copy.search}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape" && value) {
            event.stopPropagation();
            onChange("");
          }
        }}
        className="h-bar rounded-full pl-9 text-meta max-sm:text-[16px]"
      />
    </div>
  );
}

/* --------------------------------------------------------------- table -- */

/**
 * Five columns inside the 760 px page column. A phone stacks the same cells:
 * contact and value, the next step, then stage and last activity.
 */
const columns =
  "grid grid-cols-[auto_minmax(0,1fr)_auto] gap-x-4 md:grid-cols-[minmax(0,1fr)_6.25rem_minmax(0,1.1fr)_6.25rem_4.5rem]";

function ContactTable({
  rows,
  loading,
  copy,
  language,
  onOpen,
  onClear,
}: {
  rows: CrmContact[];
  loading: boolean;
  copy: CrmCopy;
  language: Language;
  onOpen: (id: string) => void;
  onClear?: () => void;
}) {
  const { byHandle } = useActors();
  const me = useMe();
  const update = useUpdateContact();
  const { mayEdit } = useRights();
  const due = today();
  return (
    <div className="min-w-0">
      <div
        aria-hidden="true"
        className={cx(
          columns,
          "border-b border-line pb-2 text-eyebrow font-medium text-text-3 max-md:hidden",
        )}
      >
        <span>{copy.person}</span>
        <span>{copy.stage}</span>
        <span>{copy.next}</span>
        <span>{copy.last}</span>
        <span className="text-right">{copy.value}</span>
      </div>
      {loading ? (
        <ul aria-busy="true" className="divide-y divide-line">
          {[0, 1, 2].map((key) => (
            <li key={key} className="flex h-[60px] items-center gap-3">
              <span className="h-3 w-40 animate-pulse rounded-full bg-fill-2 motion-reduce:animate-none" />
              <span className="h-3 w-20 animate-pulse rounded-full bg-fill-1 motion-reduce:animate-none" />
            </li>
          ))}
        </ul>
      ) : rows.length === 0 ? (
        <div className="flex min-h-40 flex-col items-center justify-center gap-3 text-center">
          <p className="text-body text-text-2">{copy.noMatch}</p>
          {onClear && (
            <Button size="sm" variant="ghost" onClick={onClear}>
              {copy.clearFilter}
            </Button>
          )}
        </div>
      ) : (
        <ul>
          {rows.map((contact) => {
            const owner = contact.owner?.handle
              ? (byHandle.get(contact.owner.handle) ?? {
                  handle: contact.owner.handle,
                  name: contact.owner.name ?? contact.owner.handle,
                  kind: "human" as const,
                })
              : undefined;
            const hasNext = !!(contact.nextStep || contact.nextStepOn);
            const overdue =
              contact.nextStepOn !== null &&
              contact.nextStepOn < due &&
              contact.stage !== "won" &&
              contact.stage !== "lost";
            return (
              <li
                key={contact.id}
                className={cx(
                  columns,
                  "group relative -mx-3 items-start gap-y-1.5 rounded-control px-3 py-3 text-meta transition-colors duration-150 hover-fine:bg-fill-1",
                  "before:absolute before:inset-x-3 before:top-0 before:h-px before:bg-line first:before:hidden",
                  contact.archivedAt && "opacity-60",
                )}
              >
                <div className="min-w-0 max-md:col-span-2">
                  <button
                    type="button"
                    onClick={() => onOpen(contact.id)}
                    className="block max-w-full text-left text-body font-medium text-text outline-none after:absolute after:inset-0 after:rounded-control focus-visible:after:outline-2 focus-visible:after:outline-strom"
                  >
                    <MarkedTitle
                      title={contact.name}
                      show={contact.sharedDraft}
                    />
                  </button>
                  {(contact.company || contact.role) && (
                    <p
                      className="truncate text-text-2"
                      title={[contact.company, contact.role]
                        .filter(Boolean)
                        .join(" · ")}
                    >
                      {contact.company || contact.role}
                    </p>
                  )}
                </div>
                <StageSelect
                  plain
                  label={`${copy.stage}: ${contact.name}`}
                  value={contact.stage}
                  onChange={
                    mayEdit(contact.projectId)
                      ? (next) =>
                          update.mutate({
                            id: contact.id,
                            patch: { stage: next },
                          })
                      : undefined
                  }
                  className="z-[1] -my-[3px] -ml-2.5 max-md:order-4 max-md:w-fit md:w-[8rem] max-md:my-0"
                />
                <div
                  className={cx(
                    "min-w-0 max-md:order-3 max-md:col-span-3",
                    !hasNext && "max-md:hidden",
                  )}
                >
                  {contact.nextStep && (
                    <p
                      className="line-clamp-2 leading-[22px] text-text [overflow-wrap:anywhere]"
                      title={contact.nextStep}
                    >
                      {contact.nextStep}
                    </p>
                  )}
                  {contact.nextStepOn && (
                    <p
                      className={cx(
                        "tabular-nums",
                        overdue ? "text-glut-ink" : "text-text-3",
                      )}
                    >
                      {dayText(contact.nextStepOn, language)}
                    </p>
                  )}
                  {!hasNext && <span className="text-text-3">–</span>}
                </div>
                <div
                  className="flex min-w-0 self-center max-md:order-5 max-md:col-span-2 max-md:items-center max-md:justify-end max-md:gap-1.5 md:flex-col md:self-start"
                  title={contact.lastInteractionTitle ?? undefined}
                >
                  {contact.lastInteractionAt ? (
                    <p className="truncate leading-[22px] text-text-2">
                      {timeAgo(contact.lastInteractionAt, undefined, language)}
                    </p>
                  ) : (
                    <span className="text-text-3 max-md:hidden">–</span>
                  )}
                  {contact.meetingCount > 0 && (
                    <p className="truncate text-text-3 tabular-nums max-md:order-first max-md:after:ml-1.5 max-md:after:content-['·']">
                      {copy.meetings(contact.meetingCount)}
                    </p>
                  )}
                </div>
                <div className="flex flex-col items-end gap-1 max-md:order-2">
                  <span className="leading-[22px] whitespace-nowrap text-text tabular-nums">
                    {contact.valueCents !== null &&
                      money(language, contact.valueCents)}
                  </span>
                  {/* Your own contacts need no face beside them. */}
                  {owner && owner.handle !== me.handle && (
                    <span title={`${copy.owner}: ${owner.name}`}>
                      <Avatar actor={owner} size="xs" />
                    </span>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

/* --------------------------------------------------------------- empty -- */

function EmptyCrm({
  project,
  copy,
  onAdd,
}: {
  project: Project;
  copy: CrmCopy;
  /** None for somebody who may only read the project. */
  onAdd?: () => void;
}) {
  return (
    <div className="flex min-h-64 flex-col items-center justify-center gap-5 px-6 py-10 text-center">
      <div className="flex max-w-[46ch] flex-col gap-1.5">
        <p className="text-[17px] leading-6 font-medium text-balance text-text-2">
          {copy.empty(project.name)}
        </p>
        <p className="text-body text-balance text-text-3">{copy.emptyHint}</p>
      </div>
      {onAdd && (
        <>
          <Button variant="primary" icon={<IconPlus />} onClick={onAdd}>
            {copy.addFirst}
          </Button>
          <p className="text-[12.5px] text-text-3">
            {copy.cliHint}{" "}
            <code className="rounded-[6px] bg-fill-1 px-1.5 py-0.5 font-mono text-text-2">
              {copy.cli(project.slug)}
            </code>
          </p>
        </>
      )}
    </div>
  );
}

/* -------------------------------------------------------------- create -- */

const fieldLabel = "mb-1 block text-[12.5px] font-medium text-text-3";

function CreateContact({
  open,
  onOpenChange,
  project,
  onOpen,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  project: Project;
  onOpen: (id: string) => void;
}) {
  const copy = useCrmCopy();
  const language = useLanguage();
  const me = useMe();
  const client = useQueryClient();
  const ids = useId();
  const notes = useNewNotes();
  const nameRef = useRef<HTMLInputElement>(null);
  const blank = {
    name: "",
    company: "",
    role: "",
    email: "",
    stage: "lead" as CrmStage,
    value: "",
    nextStep: "",
    when: "",
  };
  const [form, setForm] = useState(blank);
  const set =
    (key: keyof typeof blank) => (event: { target: { value: string } }) =>
      setForm((f) => ({ ...f, [key]: event.target.value }));
  const cents = parseEuros(form.value);
  const day = parseDay(form.when, language);

  const create = useMutation({
    mutationFn: createContact,
    onSuccess: (contact) => {
      void client.invalidateQueries({ queryKey: ["crm"] });
      setForm(blank);
      notes.clear();
      onOpenChange(false);
      toast(copy.created(contact.name), {
        action: { label: copy.openContact, onClick: () => onOpen(contact.id) },
      });
    },
    onError: () => toast.error(copy.saveFailed),
  });

  const ready =
    form.name.trim() !== "" &&
    cents !== undefined &&
    day !== undefined &&
    !notes.uploading &&
    !create.isPending;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!ready) return;
    const text = (value: string) => value.trim() || undefined;
    create.mutate({
      project: project.slug,
      name: form.name.trim(),
      notes: notes.value,
      company: text(form.company),
      role: text(form.role),
      email: text(form.email),
      stage: form.stage,
      valueCents: cents ?? undefined,
      nextStep: text(form.nextStep),
      nextStepOn: day ?? undefined,
      owner: me.handle,
    });
  };

  const field = (
    key: Exclude<keyof typeof blank, "stage">,
    text: string,
    extra: Partial<ComponentProps<"input">> = {},
  ) => (
    <div className={extra.className}>
      <label htmlFor={`${ids}-${key}`} className={fieldLabel}>
        {text}
      </label>
      <Input
        id={`${ids}-${key}`}
        value={form[key]}
        onChange={set(key)}
        {...extra}
        className="h-10 rounded-[12px]"
      />
    </div>
  );

  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={copy.newTitle}
      initialFocus={nameRef}
    >
      <form
        onSubmit={submit}
        className="grid gap-3 px-6 pt-3 pb-6 sm:grid-cols-2"
      >
        <div className="sm:col-span-2">
          <label htmlFor={`${ids}-name`} className={fieldLabel}>
            {copy.name}
          </label>
          <Input
            ref={nameRef}
            id={`${ids}-name`}
            required
            autoComplete="off"
            value={form.name}
            onChange={set("name")}
            className="h-11 rounded-[12px] text-title"
          />
        </div>
        {field("company", copy.company, {
          autoComplete: "organization",
        })}
        {field("role", copy.role, {
          autoComplete: "organization-title",
        })}
        {field("email", copy.email, {
          type: "email",
          autoComplete: "off",
        })}
        <div>
          <span aria-hidden="true" className={fieldLabel}>
            {copy.stage}
          </span>
          <StageSelect
            size="md"
            label={copy.stage}
            value={form.stage}
            onChange={(stage) => setForm((f) => ({ ...f, stage }))}
            className="h-10 w-full"
          />
        </div>
        <div className="sm:col-span-2 min-w-0">{notes.field}</div>
        {field("nextStep", copy.next, {
          placeholder: copy.nextPlaceholder,
          className: "sm:col-span-2",
        })}
        <div>
          <label htmlFor={`${ids}-when`} className={fieldLabel}>
            {copy.when}
          </label>
          <Input
            id={`${ids}-when`}
            value={form.when}
            onChange={set("when")}
            placeholder={copy.whenPlaceholder}
            aria-invalid={day === undefined || undefined}
            aria-describedby={`${ids}-when-hint`}
            className="h-10 rounded-[12px] tabular-nums"
          />
          <p
            id={`${ids}-when-hint`}
            className={cx(
              "mt-1 min-h-[18px] text-[12.5px] tabular-nums",
              day === undefined ? "text-glut-ink" : "text-text-3",
            )}
          >
            {day === undefined
              ? copy.badDate
              : day
                ? dayText(day, language)
                : ""}
          </p>
        </div>
        <div>
          <label htmlFor={`${ids}-value`} className={fieldLabel}>
            {copy.value} (€)
          </label>
          <Input
            id={`${ids}-value`}
            inputMode="decimal"
            value={form.value}
            onChange={set("value")}
            placeholder={copy.valuePlaceholder}
            aria-invalid={cents === undefined || undefined}
            aria-describedby={`${ids}-value-hint`}
            className="h-10 rounded-[12px] tabular-nums"
          />
          <p
            id={`${ids}-value-hint`}
            className={cx(
              "mt-1 min-h-[18px] text-[12.5px] tabular-nums",
              cents === undefined ? "text-glut-ink" : "text-text-3",
            )}
          >
            {cents === undefined
              ? copy.badValue
              : cents
                ? money(language, cents)
                : ""}
          </p>
        </div>
        <div className="flex justify-end pt-1 sm:col-span-2">
          <Button type="submit" variant="primary" disabled={!ready}>
            {copy.create}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
