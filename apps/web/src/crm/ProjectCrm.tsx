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
import { useLanguage } from "../i18n";
import { useActors, useMe } from "../shell/data";
import type { Project } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { Input } from "../ui/Input";
import { IconPlus, IconSearch } from "../ui/icons";
import { toast } from "../ui/Toast";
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
  relative,
  StageDot,
  StageSelect,
  today,
  useCrmCopy,
  useUpdateContact,
} from "./ContactSheet";

/**
 * A project's people and companies: where each one stands, what comes next
 * and what happened last. One calm strip of stages on top, one row per
 * contact below; a row opens the contact's dossier at the right edge.
 */
export function ProjectCrm({ project }: { project: Project }) {
  const copy = useCrmCopy();
  const language = useLanguage();
  const [stage, setStage] = useState<CrmStage | "all">("all");
  const [search, setSearch] = useState("");
  const [archived, setArchived] = useState(false);
  const [creating, setCreating] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const query = useQuery(contactsQuery(project.slug, archived));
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

  const empty = query.data && contacts.length === 0 && !archived;
  return (
    <section aria-label="CRM" className="pb-28">
      {empty ? (
        <EmptyCrm
          project={project}
          copy={copy}
          onAdd={() => setCreating(true)}
        />
      ) : (
        <>
          <div className="mb-3 flex flex-wrap items-center gap-x-4 gap-y-3">
            <StageFilter
              value={stage}
              onChange={setStage}
              counts={pipeline?.byStage}
              total={contacts.length}
              copy={copy}
            />
            <div className="ml-auto flex min-w-0 items-center gap-2 max-sm:w-full">
              {pipeline && pipeline.totalValueCents > 0 && (
                <p
                  className="mr-1 flex shrink-0 items-baseline gap-1.5 text-meta whitespace-nowrap text-text-3 max-sm:hidden"
                  title={copy.open(pipeline.openCount)}
                >
                  {copy.pipeline}
                  <span className="font-medium text-text tabular-nums">
                    {money(language, pipeline.totalValueCents)}
                  </span>
                </p>
              )}
              <SearchField value={search} onChange={setSearch} copy={copy} />
              <Button
                variant="primary"
                size="sm"
                icon={<IconPlus />}
                onClick={() => setCreating(true)}
                className="h-9 pointer-coarse:h-10"
              >
                {copy.add}
              </Button>
            </div>
          </div>
          <ContactTable
            rows={rows}
            loading={!query.data}
            copy={copy}
            language={language}
            onOpen={setSelected}
            onClear={
              stage !== "all" || search
                ? () => {
                    setStage("all");
                    setSearch("");
                  }
                : undefined
            }
          />
          {query.data && (
            <div className="mt-4 flex justify-center">
              <Button
                variant="ghost"
                size="sm"
                aria-pressed={archived}
                onClick={() => setArchived((v) => !v)}
                className="text-text-3"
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
        onOpen={setSelected}
      />
      <ContactSheet
        contactId={selected}
        preview={preview}
        onClose={() => setSelected(null)}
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

/* --------------------------------------------------------------- strip -- */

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
  const pill = (id: CrmStage | "all", text: string, count: number) => (
    <button
      key={id}
      type="button"
      aria-pressed={value === id}
      onClick={() => onChange(value === id && id !== "all" ? "all" : id)}
      className={cx(
        "press inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full px-3 text-meta outline-none transition-[background-color,color,box-shadow] duration-150 ease-out focus-visible:outline-solid pointer-coarse:h-10",
        value === id
          ? "bg-fill-3 font-medium text-text shadow-[inset_0_0_0_1px_var(--color-line-strong)]"
          : "text-text-2 hover-fine:bg-fill-1 hover-fine:text-text",
      )}
    >
      {id !== "all" && <StageDot stage={id} />}
      {text}
      <span
        className={cx(
          "tabular-nums",
          count === 0 ? "text-text-3/70" : "text-text-3",
        )}
      >
        {count}
      </span>
    </button>
  );
  return (
    // biome-ignore lint/a11y/useSemanticElements: a row of toggle buttons, not a form.
    <div
      role="group"
      aria-label={copy.filter}
      className="-mx-1 flex min-w-0 items-center gap-0.5 overflow-x-auto px-1 no-scrollbar max-sm:w-full"
    >
      {pill("all", copy.all, total)}
      {crmStages.map((stage) =>
        pill(stage, copy.stages[stage], counts?.[stage] ?? 0),
      )}
    </div>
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
    <div className="relative min-w-0 flex-1 sm:w-48 sm:flex-none">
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
        className="h-9 rounded-full pl-9 text-meta pointer-coarse:h-10 max-sm:text-[16px]"
      />
    </div>
  );
}

/* --------------------------------------------------------------- table -- */

const columns =
  "md:grid md:grid-cols-[minmax(0,1.45fr)_7.75rem_minmax(0,1.2fr)_minmax(0,1fr)_4.75rem_1.5rem] md:items-center md:gap-x-3";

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
  const update = useUpdateContact();
  const now = Date.now();
  const due = today();
  return (
    <div>
      <div
        aria-hidden="true"
        className={cx(
          columns,
          "hidden border-b border-line px-3 pb-2 text-[12.5px] font-medium text-text-3",
        )}
      >
        <span>{copy.person}</span>
        <span>{copy.stage}</span>
        <span>{copy.next}</span>
        <span>{copy.last}</span>
        <span className="text-right">{copy.value}</span>
        <span />
      </div>
      {loading ? (
        <ul aria-busy="true" className="divide-y divide-line">
          {[0, 1, 2].map((key) => (
            <li key={key} className="flex h-[60px] items-center gap-3 px-3">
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
        <ul className="divide-y divide-line">
          {rows.map((contact) => {
            const owner = contact.owner?.handle
              ? (byHandle.get(contact.owner.handle) ?? {
                  handle: contact.owner.handle,
                  name: contact.owner.name ?? contact.owner.handle,
                  kind: "human" as const,
                })
              : undefined;
            const subtitle = [contact.company, contact.role]
              .filter(Boolean)
              .join(" · ");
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
                  "group relative flex flex-col gap-1.5 px-3 py-3 transition-colors duration-150 ease-out hover-fine:bg-fill-1 md:py-2.5",
                  contact.archivedAt && "opacity-60",
                )}
              >
                <div className="flex min-w-0 items-start justify-between gap-3">
                  <div className="min-w-0">
                    <button
                      type="button"
                      onClick={() => onOpen(contact.id)}
                      className="block max-w-full truncate text-left text-body font-medium text-text outline-none after:absolute after:inset-0 after:rounded-[12px] after:content-[''] focus-visible:after:shadow-[inset_0_0_0_1.5px_var(--color-strom)]"
                    >
                      {contact.name}
                    </button>
                    {subtitle && (
                      <p className="truncate text-meta text-text-2">
                        {subtitle}
                      </p>
                    )}
                  </div>
                  {contact.valueCents !== null && (
                    <span className="shrink-0 text-meta text-text tabular-nums md:hidden">
                      {money(language, contact.valueCents)}
                    </span>
                  )}
                </div>
                <div className="relative z-[1] w-fit max-w-full md:w-full">
                  <StageSelect
                    label={`${copy.stage}: ${contact.name}`}
                    value={contact.stage}
                    onChange={(next) =>
                      update.mutate({
                        id: contact.id,
                        patch: { stage: next },
                      })
                    }
                    className="w-full"
                  />
                </div>
                <div className="min-w-0 text-meta">
                  {contact.nextStep || contact.nextStepOn ? (
                    <p className="flex min-w-0 items-baseline gap-2">
                      {contact.nextStep && (
                        <span className="truncate text-text">
                          {contact.nextStep}
                        </span>
                      )}
                      {contact.nextStepOn && (
                        <span
                          className={cx(
                            "shrink-0 tabular-nums",
                            overdue ? "text-glut-ink" : "text-text-3",
                          )}
                        >
                          {dayText(contact.nextStepOn, language)}
                        </span>
                      )}
                    </p>
                  ) : (
                    <span className="text-text-3 max-md:hidden">–</span>
                  )}
                </div>
                <div className="min-w-0 text-meta">
                  {contact.lastInteractionAt ? (
                    <p className="flex min-w-0 items-baseline gap-2">
                      <span className="truncate text-text-2">
                        {contact.lastInteractionTitle}
                      </span>
                      <span className="shrink-0 text-text-3 tabular-nums">
                        {relative(contact.lastInteractionAt, language, now)}
                      </span>
                    </p>
                  ) : (
                    <span className="text-text-3 max-md:hidden">
                      {copy.noActivity}
                    </span>
                  )}
                  {contact.meetingCount > 0 && (
                    <span className="mt-0.5 inline-flex items-center gap-1.5 text-[12.5px] text-text-3 tabular-nums">
                      <StageDot stage="meeting" className="size-1.5" />
                      {copy.meetings(contact.meetingCount)}
                    </span>
                  )}
                </div>
                <span className="text-right text-meta text-text tabular-nums max-md:hidden">
                  {contact.valueCents !== null
                    ? money(language, contact.valueCents)
                    : ""}
                </span>
                <span className="flex justify-end max-md:hidden">
                  {owner && <Avatar actor={owner} size="xs" />}
                </span>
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
  onAdd: () => void;
}) {
  return (
    <div className="flex min-h-64 flex-col items-center justify-center gap-5 px-6 py-10 text-center">
      <div className="flex max-w-[46ch] flex-col gap-1.5">
        <p className="text-[17px] leading-6 font-medium text-balance text-text-2">
          {copy.empty(project.name)}
        </p>
        <p className="text-body text-balance text-text-3">{copy.emptyHint}</p>
      </div>
      <Button variant="primary" icon={<IconPlus />} onClick={onAdd}>
        {copy.addFirst}
      </Button>
      <p className="text-[12.5px] text-text-3">
        {copy.cliHint}{" "}
        <code className="rounded-[6px] bg-fill-1 px-1.5 py-0.5 font-mono text-text-2">
          {copy.cli(project.slug)}
        </code>
      </p>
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
    !create.isPending;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!ready) return;
    const text = (value: string) => value.trim() || undefined;
    create.mutate({
      project: project.slug,
      name: form.name.trim(),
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
            className="h-10 w-full [&_select]:h-10"
          />
        </div>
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
