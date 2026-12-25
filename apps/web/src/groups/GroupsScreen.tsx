import { useQuery } from "@tanstack/react-query";
import type { OpInput } from "@zack/core";
import { fieldLimits } from "@zack/core/text-limits";
import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { EmptyState } from "../ui/EmptyState";
import { FieldMessage, Input } from "../ui/Input";
import { IconPlus } from "../ui/icons";
import { PageTabs } from "../ui/PageTabs";
import { toast } from "../ui/Toast";
import { GroupPane } from "./GroupPane";
import { landFocus } from "./land-focus";
import {
  type Group,
  type GroupsPlace,
  groupsQuery,
  isAlone,
  ruleText,
} from "./model";
import { ProjectAccess } from "./ProjectAccess";
import { ProjectsOverview } from "./ProjectsOverview";
import { BackToList, ListButton, twoPanes } from "./panes";
import { useChange, useGroupName } from "./parts";
import { saidNo } from "./second-yes";
import { WhoSees } from "./WhoSees";

const small = "sm:w-[min(460px,calc(100vw-32px))]";

/**
 * Who may see which project: the groups with their people and projects, every
 * project with every group, and what one person sees. In the settings window
 * and as a page of its own; the page keeps the place in its address.
 */
export function GroupsScreen({
  start = {},
  onPlace,
}: {
  start?: GroupsPlace;
  onPlace?: (place: GroupsPlace) => void;
}) {
  const t = useT();
  const language = useLanguage();
  const me = useMe();
  const groupName = useGroupName();
  const owner = me.kind === "human" && me.role === "owner";
  const { data, error } = useQuery({ ...groupsQuery, enabled: owner });
  const [kept, setKept] = useState(start);
  const place = onPlace ? start : kept;
  const go = (next: GroupsPlace) => (onPlace ?? setKept)({ ...place, ...next });
  const [naming, setNaming] = useState<"new" | Group | null>(null);
  // A new group takes the focus with its name, and so does the one that takes
  // the place of a deleted group: the button that was pressed may be gone.
  const heading = useRef<HTMLHeadingElement>(null);
  const screen = useRef<HTMLDivElement>(null);
  // The name field takes the focus before the dialog could note who had it.
  const opener = useRef<Element | null>(null);
  const isNew = useRef(false);
  const name = (what: "new" | Group) => {
    opener.current = document.activeElement;
    isNew.current = false;
    setNaming(what);
  };
  const [toFocus, setToFocus] = useState<{ group?: string; gone?: string }>();
  const shownId = (
    data?.groups.find(({ id }) => id === place.group) ?? data?.groups[0]
  )?.id;
  useEffect(() => {
    if (!toFocus || toFocus.gone === shownId) return;
    if (toFocus.group && toFocus.group !== shownId) return;
    // Somebody opened the next name dialog already: the focus is theirs.
    if (naming) return setToFocus(undefined);
    return landFocus(
      () => heading.current ?? screen.current,
      () => setToFocus(undefined),
    );
  }, [toFocus, shownId, naming]);
  const remove = useChange((input: OpInput<"group.delete">) =>
    op("group.delete", input),
  );
  if (!owner) return <EmptyState>{t("groups.errorOwner")}</EmptyState>;
  if (error)
    return (
      <p role="alert" className="text-body text-text-2">
        {errorText(error)}
      </p>
    );
  if (!data) return <div className="h-60" />;
  const tab = place.tab ?? "groups";
  const chosen = data.groups.find(({ id }) => id === place.group);
  const group = chosen ?? data.groups[0];
  const explained = data.projects.find(({ slug }) => slug === place.project);
  // Everyone is always there; the first group of one's own is still to come.
  const own = data.groups.some(({ builtIn }) => !builtIn);
  const create = (
    <Button
      variant={own ? "secondary" : "primary"}
      icon={<IconPlus />}
      onClick={() => name("new")}
    >
      {t(own ? "groups.new" : "groups.createFirst")}
    </Button>
  );
  return (
    <div
      ref={screen}
      tabIndex={-1}
      className="@container flex min-w-0 flex-col gap-5 outline-none"
    >
      {!data.enforced && (
        <p className="max-w-[68ch] text-body text-pretty text-bernstein">
          {t("groups.off")}
        </p>
      )}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <PageTabs
          label={t("webUi.view")}
          tabs={[
            {
              id: "groups",
              label: t("groups.title"),
              count: data.groups.length,
            },
            { id: "projects", label: t("groups.tabProjects") },
            { id: "who", label: t("groups.tabWho") },
          ]}
          value={tab}
          onChange={(id) => go({ tab: id === "groups" ? undefined : id })}
        />
        {tab === "groups" && data.enforced && group && create}
      </div>
      {isAlone(data) && (
        <p className="max-w-[72ch] text-body text-pretty text-text">
          {t(ruleText.alone)}
        </p>
      )}
      {tab === "groups" && (
        <p className="max-w-[72ch] text-meta text-pretty text-text-2">
          {t(ruleText.group)} {!own && t(ruleText.firstGroup)}
        </p>
      )}
      {tab === "groups" && group && (
        <div className={twoPanes}>
          <ul
            aria-label={t("groups.title")}
            className={cx(
              "flex min-w-0 flex-col gap-0.5",
              chosen && "@max-2xl:hidden",
            )}
          >
            {data.groups.map((item) => (
              <li key={item.id}>
                <ListButton
                  current={item === group}
                  onClick={() => go({ group: item.id })}
                  title={groupName(item)}
                  mark={item.builtIn ? t("groups.builtIn") : undefined}
                  detail={t("groups.counts", {
                    people: item.members.length,
                    projects: item.projects.length,
                  })}
                />
              </li>
            ))}
          </ul>
          <div className={cx("min-w-0", !chosen && "@max-2xl:hidden")}>
            <BackToList onClick={() => go({ group: undefined })}>
              {t("groups.allGroups")}
            </BackToList>
            <GroupPane
              key={group.id}
              group={group}
              overview={data}
              heading={heading}
              rename={() => name(group)}
              remove={() =>
                remove.mutate(
                  { group: group.id },
                  {
                    onSuccess: ({ closed }) => {
                      toast(
                        [
                          t("groups.deleted", { group: group.name }),
                          closed.length &&
                            t("groups.staysClosed", {
                              projects: closed
                                .map(({ name }) => name)
                                .join(", "),
                            }),
                        ]
                          .filter(Boolean)
                          .join(" "),
                      );
                      setToFocus({ gone: group.id });
                    },
                    onError: (failure) =>
                      !saidNo(failure) &&
                      toast.error(errorText(failure, language)),
                  },
                )
              }
            />
          </div>
        </div>
      )}
      {tab === "projects" && (
        <ProjectsOverview
          overview={data}
          explain={(project) => go({ project })}
          ask={(who) => go({ tab: "who", who })}
        />
      )}
      {tab === "who" && (
        <WhoSees
          overview={data}
          who={place.who}
          choose={(who) => go({ who })}
        />
      )}
      <Dialog
        open={naming !== null}
        onOpenChange={(next) => !next && setNaming(null)}
        title={t(naming === "new" ? "groups.new" : "groups.renameTitle")}
        description={naming === "new" ? t(ruleText.group) : undefined}
        finalFocus={() =>
          isNew.current
            ? heading.current
            : (opener.current as HTMLElement | null)
        }
        className={small}
      >
        {naming && (
          <NameForm
            group={naming === "new" ? undefined : naming}
            close={() => setNaming(null)}
            created={(id) => {
              isNew.current = true;
              setToFocus({ group: id });
              go({ tab: undefined, group: id });
            }}
          />
        )}
      </Dialog>
      <Dialog
        open={!!explained}
        onOpenChange={(next) => !next && go({ project: undefined })}
        title={t("groups.explainTitle", { project: explained?.name ?? "" })}
        className={small}
      >
        {explained && (
          <ProjectAccess
            key={explained.slug}
            project={{ ...explained, parentId: explained.parent }}
          />
        )}
      </Dialog>
    </div>
  );
}

function NameForm({
  group,
  close,
  created,
}: {
  group?: Group;
  close: () => void;
  created?: (id: string) => void;
}) {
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
    else
      create.mutate(
        { name: name.trim() },
        {
          ...then,
          onSuccess: (group) => {
            close();
            created?.((group as { id: string }).id);
          },
        },
      );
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
          placeholder={group ? undefined : t("groups.namePlaceholder")}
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
