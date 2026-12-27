import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { agentFormHandle, agentFront, isAiAuthor } from "@zack/core/agent-name";
import { fieldLimits } from "@zack/core/text-limits";
import {
  type FormEvent,
  type KeyboardEvent,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { AgentProjects } from "../groups/AgentProjects";
import { useT } from "../i18n";
import { useShortcut } from "../keyboard/registry";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { handlePattern, handleRule } from "../settings/Settings";
import { useActors, useMe } from "../shell/data";
import type { Actor } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { EmptyState } from "../ui/EmptyState";
import { FieldMessage, Input } from "../ui/Input";
import { IconMore, IconPlus } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { toast } from "../ui/Toast";
import { AgentDraftLimit } from "./AgentDraftLimit";
import { AgentProfile } from "./AgentProfile";
import { PersonalChores } from "./ChoreActivity";
import { ChoreSwitch } from "./ChoreSwitch";
import { Connections, DisconnectAll } from "./Connections";
import { OldHandles } from "./OldHandles";
import { allAgentsQuery } from "./queries";
import { agentHash, useSignInJump } from "./sign-in-links";
import { Tokens } from "./Tokens";
import { WorkerDelivery } from "./Workers";

/**
 * My agents (the owner sees every agent), each with its tokens, plus an
 * inline form to create one.
 */
export function AgentList({ requested }: { requested: boolean }) {
  const t = useT();
  const me = useMe();
  const { byId, byHandle } = useActors();
  const agents = useQuery(allAgentsQuery).data ?? [];
  const { data: connections } = useQuery(opQuery("connection.list", {}));
  useSignInJump(connections, byHandle);
  const client = useQueryClient();
  const [editing, setEditing] = useState<Actor | null>(null);
  const update = async (
    handle: string,
    change: { disabled: boolean },
    done?: string,
  ) => {
    try {
      await op("actor.update", { handle, ...change });
      await client.invalidateQueries({ queryKey: opKey("actor.list") });
      await client.invalidateQueries({ queryKey: opKey("ai.chores") });
      if (done) toast(done);
    } catch (error) {
      toast.error(errorText(error));
      throw error;
    }
  };
  const [adding, setAdding] = useState(false);
  const addButton = useRef<HTMLButtonElement>(null);
  /** The form is gone: keep the keyboard on the page, not on <body>. */
  const doneAdding = () => {
    setAdding(false);
    requestAnimationFrame(() => addButton.current?.focus());
  };
  const navigate = useNavigate({ from: "/agents" });
  useShortcut("agent.new", () => setAdding(true));
  useEffect(() => {
    if (!requested) return;
    setAdding(true);
    void navigate({
      search: (previous) => ({ ...previous, neu: undefined }),
      replace: true,
      resetScroll: false,
    });
  }, [requested, navigate]);
  const visible = agents.filter(
    (agent) => agent.ownerId === me.id || me.role === "owner",
  );
  const mine = visible.filter((agent) => agent.ownerId === me.id);
  const others = visible.filter((agent) => agent.ownerId !== me.id);

  return (
    <div className="flex flex-col gap-3">
      {editing && (
        <Dialog
          open
          onOpenChange={(open) => !open && setEditing(null)}
          title={t("webAgents.renameTitle", { handle: editing.handle })}
        >
          <AgentForm agent={editing} onDone={() => setEditing(null)} />
        </Dialog>
      )}
      {visible.length === 0 && !adding && (
        <EmptyState
          className="min-h-32 rounded-[18px] border border-dashed border-line-strong"
          action={
            <Button
              icon={<IconPlus />}
              shortcut="agent.new"
              onClick={() => setAdding(true)}
            >
              {t("webAgents.createAgent")}
            </Button>
          }
        >
          {t("webAgents.noAgents")}
        </EmptyState>
      )}
      {[...mine, ...others].map((agent) => {
        if (isAiAuthor(agent))
          return (
            <article
              key={agent.id}
              id={agentHash(agent.handle)}
              className="glass-tile scroll-mt-24 rounded-[18px] px-5 py-3.5"
            >
              <p className="font-medium text-text">{agent.name}</p>
              <p className="text-meta text-text-2">{t("webAgents.builtIn")}</p>
            </article>
          );
        const owner = agent.ownerId ? byId.get(agent.ownerId) : undefined;
        return (
          <article
            key={agent.id}
            id={agentHash(agent.handle)}
            className="glass-tile scroll-mt-24 rounded-[18px] px-3 pt-3.5 pb-2"
          >
            <header
              className={cx(
                "flex items-center gap-3 px-2 pb-2",
                agent.disabledAt && "opacity-60",
              )}
            >
              <Avatar actor={agent} size="md" />
              <div className="min-w-0 flex-1">
                <p className="flex min-w-0 flex-wrap items-baseline gap-1.5">
                  <span className="max-w-full [overflow-wrap:anywhere] font-mono text-[14.5px] font-medium text-text">
                    {agent.handle}
                  </span>
                  <span className="min-w-0 truncate text-meta text-text-2">
                    ·{" "}
                    {agent.disabledAt
                      ? t("webAgents.switchedOff")
                      : owner && owner.id !== me.id
                        ? t("webAgents.ownedBy", { name: owner.name })
                        : owner
                          ? t("webAgents.ownedByYou")
                          : t("webAgents.noOwner")}
                  </span>
                </p>
                <p className="truncate text-meta text-text-2">{agent.name}</p>
              </div>
              <Menu
                label={t("webAgents.moreFor", { handle: agent.handle })}
                trigger={<Button variant="ghost" square icon={<IconMore />} />}
                items={[
                  ...(agent.ownerId
                    ? [
                        {
                          label: t("webAgents.rename"),
                          onSelect: () => setEditing(agent),
                        },
                      ]
                    : []),
                  {
                    label: t("webAgents.agentHistory"),
                    onSelect: () =>
                      void navigate({
                        to: "/verlauf",
                        search: { von: agent.handle },
                      }),
                  },
                  agent.disabledAt
                    ? {
                        label: t("webAgents.turnOnAgain"),
                        onSelect: () =>
                          void update(
                            agent.handle,
                            { disabled: false },
                            t("webAgents.agentOnAgain", {
                              handle: agent.handle,
                            }),
                          ),
                      }
                    : {
                        label: t("webAgents.turnOff"),
                        onSelect: () =>
                          void update(
                            agent.handle,
                            { disabled: true },
                            t("webAgents.agentOff", { handle: agent.handle }),
                          ),
                      },
                ]}
              />
            </header>
            <OldHandles id={agent.id} agent />
            {connections && (
              <Connections
                rows={connections.filter((row) => row.agent === agent.handle)}
                own={agent.ownerId === me.id}
                hasSettings={
                  owner?.id === me.id ||
                  (!agent.disabledAt && me.kind === "human")
                }
              />
            )}
            <AgentProjects agent={agent.handle} />
            {agent.ownerId === me.id && <ChoreSwitch id={agent.id} />}
            {!agent.disabledAt && me.kind === "human" && (
              <AgentDraftLimit
                key={agent.capabilityProfile?.draftLimit ?? "none"}
                agent={agent.handle}
                limit={agent.capabilityProfile?.draftLimit}
              />
            )}
            {owner?.id === me.id && (
              <AgentProfile
                handle={agent.handle}
                profile={agent.capabilityProfile}
                policy={agent.actionPolicy}
                preset={me.autonomyPreset ?? "safe"}
              />
            )}
            <Tokens actor={agent.handle} />
            <WorkerDelivery agent={agent.handle} />
          </article>
        );
      })}
      <DisconnectAll
        count={
          connections?.filter((row) => row.owner === me.handle).length ?? 0
        }
      />
      <PersonalChores />
      {adding ? (
        <AgentForm onDone={doneAdding} />
      ) : (
        visible.length > 0 && (
          <Button
            ref={addButton}
            variant="ghost"
            icon={<IconPlus />}
            shortcut="agent.new"
            onClick={() => setAdding(true)}
            className="self-start"
          >
            {t("webAgents.createAgent")}
          </Button>
        )
      )}
    </div>
  );
}

function AgentForm({ agent, onDone }: { agent?: Actor; onDone: () => void }) {
  const t = useT();
  const me = useMe();
  const actors = useActors();
  const client = useQueryClient();
  const [name, setName] = useState(agent?.name ?? "");
  // Undefined preserves a custom handle on open. Clearing it resumes tracking.
  const [typedHandle, setTypedHandle] = useState<string>();
  const all = useQuery(opQuery("actor.list", { disabled: true }));
  const taken = new Set(
    (all.data ?? actors.list)
      .filter((a) => a.id !== agent?.id)
      .map((a) => a.handle),
  );
  const ownerId = agent ? agent.ownerId : me.id;
  const person =
    ownerId === me.id
      ? me.handle
      : (all.data ?? actors.list).find((a) => a.id === ownerId)?.handle;
  const generatedTaken = new Set(taken);
  for (const alias of actors.aliases ?? []) {
    if (alias.agentId !== agent?.id) generatedTaken.add(alias.handle);
    if (alias.agentId !== agent?.id && (!ownerId || alias.ownerId !== ownerId))
      taken.add(alias.handle);
  }
  const suffix = person ? `-${person}` : "";
  const handle = person
    ? agentFormHandle(agent, name, typedHandle, person, generatedTaken)
    : "";
  const front = handle && person ? agentFront(handle, person) : "";
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const valid = handlePattern.test(handle);
  const unavailable = taken.has(handle);
  const hintId = useId();
  const handleId = useId();
  const nameId = useId();
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (!valid || unavailable || (agent && !name.trim())) return;
    setBusy(true);
    setError(null);
    try {
      if (agent)
        await op("actor.update", {
          handle: agent.handle,
          name: name.trim(),
          newHandle: handle,
        });
      else
        await op("agent.create", {
          handle,
          ...(name.trim() ? { name: name.trim() } : {}),
        });
      await client.invalidateQueries({ queryKey: opKey("actor.list") });
      await client.invalidateQueries({ queryKey: opKey("ai.chores") });
      if (agent)
        await client.invalidateQueries({ queryKey: opKey("connection.list") });
      onDone();
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  };
  const cancelOnEscape = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.stopPropagation();
      onDone();
    }
  };
  return (
    <form
      onSubmit={submit}
      className={cx(
        "flex flex-col gap-3",
        agent ? "px-6 pt-3 pb-6" : "glass-tile rounded-[18px] p-4",
      )}
    >
      <div className="grid grid-cols-2 gap-3 max-sm:grid-cols-1">
        <div className="flex flex-col gap-1.5">
          <label htmlFor={nameId} className="text-meta font-medium text-text-2">
            {t("webAgents.name")}
          </label>
          <Input
            id={nameId}
            autoFocus
            value={name}
            maxLength={fieldLimits.displayName}
            placeholder={t("webAgents.nameExample")}
            onChange={(event) => {
              setName(event.target.value);
              setError(null);
            }}
            onKeyDown={cancelOnEscape}
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <label
            htmlFor={handleId}
            className="text-meta font-medium text-text-2"
          >
            {t("webAgents.handle")}
          </label>
          <div className="flex min-w-0 items-center gap-1 font-mono text-[14px]">
            <Input
              id={handleId}
              value={front}
              maxLength={Math.max(0, fieldLimits.slug - suffix.length)}
              aria-invalid={!valid || unavailable}
              aria-describedby={hintId}
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              onChange={(event) => {
                setError(null);
                setTypedHandle(
                  event.target.value.toLowerCase().replace(/\s/g, "-"),
                );
              }}
              onKeyDown={cancelOnEscape}
              className="min-w-0 flex-1 font-mono text-[14px]"
            />
            <span className="max-w-[55%] break-all text-text-2">{suffix}</span>
          </div>
        </div>
      </div>
      <p
        id={hintId}
        aria-live="polite"
        className={cx(
          "text-meta",
          !valid || unavailable ? "text-glut-ink" : "text-text-2",
        )}
      >
        {!handle && person
          ? t("serverErrors.longOwner")
          : unavailable
            ? t("webAgents.handleTaken")
            : t(handleRule)}
      </p>
      <FieldMessage>{error}</FieldMessage>
      <div className="flex justify-end gap-2">
        <Button variant="ghost" onClick={onDone}>
          {t("webAgents.cancel")}
        </Button>
        <Button
          type="submit"
          variant="primary"
          disabled={busy || !valid || unavailable || (!!agent && !name.trim())}
        >
          {agent ? t("webAgents.save") : t("webAgents.create")}
        </Button>
      </div>
    </form>
  );
}
