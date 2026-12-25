import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpInput } from "@zack/core";
import { fieldLimits } from "@zack/core/text-limits";
import { type FormEvent, type ReactNode, useId, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { errorText, op, opQuery } from "../lib/api";
import { Section, Tile } from "../meetings/parts";
import { Toggle } from "../settings/Toggle";
import { useMe } from "../shell/data";
import { PageColumn, PageHeader } from "../shell/PageHeader";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { EmptyState } from "../ui/EmptyState";
import { FieldMessage, Input } from "../ui/Input";
import {
  IconCheck,
  IconChevron,
  IconPencil,
  IconPlus,
  IconTeam,
  IconTrash,
} from "../ui/icons";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";
import {
  candidates,
  type Group,
  groupsQuery,
  type Level,
  levelOf,
  type Overview,
  type ProjectRow,
  projectRows,
} from "./model";
import { saidNo } from "./second-yes";

type Open =
  | { kind: "create" }
  | { kind: "rename" | "members"; group: string }
  | { kind: "explain"; project: string }
  | null;

const levelKey = {
  none: "groups.levelNone",
  view: "groups.levelView",
  edit: "groups.levelEdit",
  admin: "groups.levelAdmin",
} as const;

function useChange<I>(mutationFn: (input: I) => Promise<unknown>) {
  const queries = useQueryClient();
  return useMutation({
    mutationFn,
    onSettled: () => queries.invalidateQueries({ queryKey: ["op"] }),
  });
}

/** Who may see which project: the groups, and one row per project. */
export function GroupsPage() {
  const t = useT();
  const me = useMe();
  const owner = me.kind === "human" && me.role === "owner";
  const { data, error } = useQuery({ ...groupsQuery, enabled: owner });
  const [open, setOpen] = useState<Open>(null);
  const group = (id: string) => data?.groups.find((item) => item.id === id);
  const close = () => setOpen(null);
  const wide = (data?.groups.length ?? 0) > 3;
  return (
    <PageColumn wide={wide}>
      <PageHeader
        title={t("groups.title")}
        meta={t("groups.hint")}
        actions={
          data?.enforced &&
          data.groups.length > 0 && (
            <Button
              icon={<IconPlus />}
              onClick={() => setOpen({ kind: "create" })}
            >
              {t("groups.new")}
            </Button>
          )
        }
      />
      {!owner && <EmptyState>{t("groups.errorOwner")}</EmptyState>}
      {owner && error && (
        <p role="alert" className="text-body text-text-2">
          {errorText(error)}
        </p>
      )}
      {data && (
        <>
          {!data.enforced && (
            <p className="mb-8 max-w-[68ch] text-body text-pretty text-bernstein">
              {t("groups.off")}
            </p>
          )}
          {data.groups.length === 0 ? (
            <EmptyState
              hint={t("groups.emptyHint")}
              action={
                data.enforced && (
                  <Button
                    variant="primary"
                    onClick={() => setOpen({ kind: "create" })}
                  >
                    {t("groups.createFirst")}
                  </Button>
                )
              }
            >
              {t("groups.empty")}
            </EmptyState>
          ) : (
            <div className="flex flex-col gap-10">
              <Section id="groups" title={t("groups.people")}>
                <Tile className="py-1">
                  <ul className="divide-y divide-line">
                    {data.groups.map((item) => (
                      <GroupRow
                        key={item.id}
                        group={item}
                        overview={data}
                        open={setOpen}
                      />
                    ))}
                  </ul>
                </Tile>
              </Section>
              <Section
                id="projects"
                title={t("nav.projects")}
                hint={t("groups.projectsHint")}
              >
                <Projects
                  overview={data}
                  explain={(project) => setOpen({ kind: "explain", project })}
                />
              </Section>
            </div>
          )}
        </>
      )}
      <Dialog
        open={open?.kind === "create"}
        onOpenChange={(next) => !next && close()}
        title={t("groups.new")}
        className="sm:w-[min(460px,calc(100vw-32px))]"
      >
        {open?.kind === "create" && <NameForm close={close} />}
      </Dialog>
      <Dialog
        open={open?.kind === "rename"}
        onOpenChange={(next) => !next && close()}
        title={t("groups.renameTitle")}
        className="sm:w-[min(460px,calc(100vw-32px))]"
      >
        {open?.kind === "rename" && (
          <NameForm group={group(open.group)} close={close} />
        )}
      </Dialog>
      <Dialog
        open={open?.kind === "members"}
        onOpenChange={(next) => !next && close()}
        title={t("groups.membersTitle", {
          group: (open?.kind === "members" && group(open.group)?.name) || "",
        })}
        description={t("groups.membersHint")}
        className="sm:w-[min(460px,calc(100vw-32px))]"
      >
        {open?.kind === "members" && data && (
          <Members group={group(open.group)} overview={data} />
        )}
      </Dialog>
      <Dialog
        open={open?.kind === "explain"}
        onOpenChange={(next) => !next && close()}
        title={t("groups.explainTitle", {
          project:
            (open?.kind === "explain" &&
              data?.projects.find(({ slug }) => slug === open.project)?.name) ||
            "",
        })}
        className="sm:w-[min(460px,calc(100vw-32px))]"
      >
        {open?.kind === "explain" && <Explanation project={open.project} />}
      </Dialog>
    </PageColumn>
  );
}

function GroupRow({
  group,
  overview,
  open,
}: {
  group: Group;
  overview: Overview;
  open: (next: Open) => void;
}) {
  const t = useT();
  const language = useLanguage();
  const remove = useChange((input: OpInput<"group.delete">) =>
    op("group.delete", input),
  );
  const names = group.members.map(
    (handle) =>
      overview.people.find((person) => person.handle === handle)?.name ??
      handle,
  );
  return (
    <li className="flex min-h-14 items-center gap-2 py-1">
      <button
        type="button"
        disabled={!overview.enforced}
        onClick={() => open({ kind: "members", group: group.id })}
        className="press -mx-2 flex min-h-12 min-w-0 flex-1 flex-col justify-center rounded-[10px] px-2 text-left outline-none hover-fine:bg-fill-1 focus-visible:outline-solid"
      >
        <span className="max-w-full truncate text-body font-medium text-text">
          {group.name}
        </span>
        <span className="max-w-full truncate text-meta text-text-2">
          {names.length ? names.join(", ") : t("groups.nobody")}
        </span>
      </button>
      {overview.enforced && (
        <Menu
          label={t("groups.menu", { group: group.name })}
          trigger={
            <Button
              variant="ghost"
              square
              icon={<IconChevron size={14} className="rotate-90" />}
            />
          }
          items={[
            {
              label: t("groups.members"),
              icon: <IconTeam size={14} />,
              onSelect: () => open({ kind: "members", group: group.id }),
            },
            {
              label: t("groups.rename"),
              icon: <IconPencil size={14} />,
              onSelect: () => open({ kind: "rename", group: group.id }),
            },
            "separator",
            {
              label: t("groups.delete"),
              icon: <IconTrash size={14} />,
              tone: "danger",
              onSelect: () =>
                remove.mutate(
                  { group: group.id },
                  {
                    onSuccess: () =>
                      toast(t("groups.deleted", { group: group.name })),
                    onError: (error) =>
                      !saidNo(error) && toast.error(errorText(error, language)),
                  },
                ),
            },
          ]}
        />
      )}
    </li>
  );
}

function NameForm({ group, close }: { group?: Group; close: () => void }) {
  const t = useT();
  const language = useLanguage();
  const create = useChange((input: OpInput<"group.create">) =>
    op("group.create", input),
  );
  const rename = useChange((input: OpInput<"group.rename">) =>
    op("group.rename", input),
  );
  const [name, setName] = useState(group?.name ?? "");
  const [error, setError] = useState("");
  const id = useId();
  const busy = create.isPending || rename.isPending;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim() || busy) return;
    const then = {
      onSuccess: close,
      onError: (failure: Error) => setError(errorText(failure, language)),
    };
    if (group) rename.mutate({ group: group.id, name: name.trim() }, then);
    else create.mutate({ name: name.trim() }, then);
  };
  return (
    <form
      onSubmit={submit}
      noValidate
      className="flex flex-col gap-3.5 px-6 pt-4 pb-6"
    >
      <div className="flex flex-col gap-1.5">
        <label htmlFor={id} className="text-eyebrow font-medium text-text-3">
          {t("settings.name")}
        </label>
        <Input
          id={id}
          autoFocus
          autoComplete="off"
          maxLength={fieldLimits.groupName}
          value={name}
          aria-invalid={!!error}
          aria-describedby={`${id}-error`}
          onChange={(event) => {
            setName(event.target.value);
            setError("");
          }}
        />
        <FieldMessage id={`${id}-error`}>{error}</FieldMessage>
      </div>
      <div className="flex justify-end gap-2 pt-1">
        <Button variant="ghost" onClick={close}>
          {t("webUi.cancel")}
        </Button>
        <Button
          type="submit"
          variant="primary"
          disabled={!name.trim() || name.trim() === group?.name || busy}
        >
          {t("settings.save")}
        </Button>
      </div>
    </form>
  );
}

function Members({ group, overview }: { group?: Group; overview: Overview }) {
  const t = useT();
  const change = useChange((input: OpInput<"group.member">) =>
    op("group.member", input),
  );
  if (!group) return null;
  return (
    <div className="flex flex-col px-6 pt-3 pb-6">
      <div className="divide-y divide-line">
        {candidates(group, overview).map((person) => (
          <div key={person.handle}>
            <Toggle
              label={person.name}
              hint={
                person.disabled
                  ? t("groups.disabledHint")
                  : person.owner
                    ? t("groups.ownerHint")
                    : `@${person.handle}`
              }
              checked={group.members.includes(person.handle)}
              busy={change.isPending}
              onChange={(member) =>
                change.mutate({
                  group: group.id,
                  person: person.handle,
                  member,
                })
              }
            />
          </div>
        ))}
      </div>
      <FieldMessage>
        {change.error ? errorText(change.error) : null}
      </FieldMessage>
    </div>
  );
}

function Projects({
  overview,
  explain,
}: {
  overview: Overview;
  explain: (project: string) => void;
}) {
  const t = useT();
  const language = useLanguage();
  const change = useChange((input: OpInput<"group.project">) =>
    op("group.project", input),
  );
  const rows = projectRows(overview);
  if (!rows.length)
    return <p className="text-body text-text-3">{t("groups.noProjects")}</p>;
  const names = new Map(
    overview.projects.map(({ slug, name }) => [slug, name]),
  );
  const set = (group: Group, row: ProjectRow, level: Level) =>
    change.mutate(
      { group: group.id, project: row.slug, level },
      {
        onSuccess: () => {
          if (!row.rule && level !== "none")
            toast(t("groups.closed", { project: row.name, group: group.name }));
        },
        onError: (error) =>
          !saidNo(error) && toast.error(errorText(error, language)),
      },
    );
  const name = (row: ProjectRow): ReactNode => (
    <button
      type="button"
      onClick={() => explain(row.slug)}
      style={{ paddingLeft: row.depth * 16 }}
      className="group/name flex min-h-12 w-full min-w-0 flex-col justify-center rounded-[8px] text-left outline-none focus-visible:outline-solid"
    >
      <span className="max-w-full truncate text-body font-medium text-text group-hover/name:underline">
        {row.name}
      </span>
      <span className="max-w-full truncate text-meta text-text-3">
        {!row.rule
          ? t("groups.everyone")
          : row.rule !== row.slug
            ? t("groups.asParent", { project: names.get(row.rule) ?? row.rule })
            : row.archived
              ? t("groups.archived")
              : t("groups.closedRow")}
      </span>
    </button>
  );
  const cell = (group: Group, row: ProjectRow, withGroup = false) => (
    <LevelMenu
      group={group}
      row={row}
      withGroup={withGroup}
      // Not while a change runs: a disabled button cannot take the focus
      // back when the question before opening a project closes.
      disabled={!overview.enforced}
      onChange={(level) => set(group, row, level)}
    />
  );
  return (
    <>
      {/* Phone: the groups as chips under each project. */}
      <Tile className="py-1 sm:hidden">
        <ul className="divide-y divide-line">
          {rows.map((row) => (
            <li key={row.slug} className="py-2">
              {name(row)}
              <div
                className="flex flex-wrap gap-1.5 pt-1 pb-1.5"
                style={{ paddingLeft: row.depth * 16 }}
              >
                {overview.groups.map((group) => (
                  <span key={group.id} className="max-w-full">
                    {cell(group, row, true)}
                  </span>
                ))}
              </div>
            </li>
          ))}
        </ul>
      </Tile>
      <Tile className="hidden overflow-x-auto py-1 sm:block">
        <table className="w-full border-collapse text-left text-meta">
          <thead>
            <tr>
              <th
                scope="col"
                className="h-10 min-w-52 pr-3 text-eyebrow font-semibold text-text-2"
              >
                {t("labels.fieldProject")}
              </th>
              {overview.groups.map((group) => (
                <th
                  key={group.id}
                  scope="col"
                  className="h-10 w-36 px-3 text-eyebrow font-semibold text-text-2"
                >
                  <span className="block max-w-36 truncate" title={group.name}>
                    {group.name}
                  </span>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.slug} className="border-t border-line">
                <th scope="row" className="max-w-0 pr-3 font-normal">
                  {name(row)}
                </th>
                {overview.groups.map((group) => (
                  <td key={group.id} className="px-1">
                    {cell(group, row)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </Tile>
    </>
  );
}

/** One cell: what this group may do here. Quiet when it comes from above. */
function LevelMenu({
  group,
  row,
  withGroup,
  disabled,
  onChange,
}: {
  group: Group;
  row: ProjectRow;
  withGroup: boolean;
  disabled: boolean;
  onChange: (level: Level) => void;
}) {
  const t = useT();
  const level = levelOf(group, row);
  const own = row.rule === row.slug;
  // An open project has no level per group: everyone may see and change it.
  const label = t(row.rule ? levelKey[level] : "groups.levelUnset");
  return (
    <Menu
      align="start"
      label={t("groups.levelFor", {
        group: group.name,
        project: row.name,
        level: label,
      })}
      trigger={
        <button
          type="button"
          disabled={disabled}
          className={cx(
            "press inline-flex h-9 max-w-full items-center gap-1.5 rounded-full px-2.5 text-meta outline-none transition-colors duration-150 hover-fine:bg-fill-2 focus-visible:outline-solid data-[popup-open]:bg-fill-2 pointer-coarse:h-11",
            withGroup && "bg-fill-1 shadow-[inset_0_0_0_1px_var(--color-line)]",
            level === "none"
              ? "text-text-3"
              : own
                ? "font-medium text-text"
                : "text-text-2",
          )}
        >
          {withGroup && (
            <span className="max-w-40 truncate font-normal text-text-2">
              {group.name}
            </span>
          )}
          <span>{label}</span>
          <IconChevron size={11} className="shrink-0 rotate-90 text-text-3" />
        </button>
      }
      items={(["edit", "view", "none"] as const).map((value) => ({
        label: t(value === "none" ? "groups.levelNoneLong" : levelKey[value]),
        icon: value === level && own ? <IconCheck size={14} /> : undefined,
        onSelect: () => onChange(value),
      }))}
    />
  );
}

function Explanation({ project }: { project: string }) {
  const t = useT();
  const { data, error } = useQuery(opQuery("access.explain", { project }));
  if (error)
    return <p className="px-6 pt-2 pb-6 text-body">{errorText(error)}</p>;
  if (!data) return <div className="h-40" />;
  const why = (person: (typeof data.people)[number]) =>
    person.level === "none"
      ? null
      : person.why === "owner"
        ? t("groups.whyOwner")
        : person.why === "groups"
          ? person.groups.join(", ")
          : person.why === "open"
            ? null
            : t("groups.whyAgent");
  return (
    <div className="flex flex-col gap-3 px-6 pt-1 pb-6">
      <p className="text-body text-text-2">
        {data.closedBy
          ? data.closedBy.slug === project
            ? t("groups.explainClosed")
            : t("groups.explainParent", { project: data.closedBy.name })
          : t("groups.openToAll")}
      </p>
      <ul className="divide-y divide-line">
        {data.people.map((person) => (
          <li
            key={person.handle}
            className="flex min-h-12 items-center justify-between gap-4 py-1.5"
          >
            <span className="min-w-0">
              <span className="block truncate text-body font-medium text-text">
                {person.name}
              </span>
              {why(person) && (
                <span className="block truncate text-meta text-text-2">
                  {why(person)}
                </span>
              )}
            </span>
            <span
              className={cx(
                "shrink-0 text-meta",
                person.level === "none" ? "text-text-3" : "text-text",
              )}
            >
              {t(
                person.level === "none"
                  ? "groups.hidden"
                  : levelKey[person.level],
              )}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}
