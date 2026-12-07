import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { type FormEvent, useEffect, useId, useState } from "react";
import { useShortcut } from "../keyboard/registry";
import { errorText, op, opKey } from "../lib/api";
import { handlePattern, handleRule } from "../settings/Settings";
import { useActors, useMe } from "../shell/data";
import { Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { EmptyState } from "../ui/EmptyState";
import { FieldMessage, Input } from "../ui/Input";
import { IconPlus } from "../ui/icons";
import { Tokens } from "./Tokens";

/**
 * My agents (the owner sees every agent), each with its tokens, plus an
 * inline form to create one.
 */
export function AgentList({ requested }: { requested: boolean }) {
  const me = useMe();
  const { agents, byId } = useActors();
  const [adding, setAdding] = useState(false);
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
      {visible.length === 0 && !adding && (
        <EmptyState
          className="min-h-32 rounded-card border border-dashed border-line"
          action={
            <Button
              icon={<IconPlus />}
              shortcut="agent.new"
              onClick={() => setAdding(true)}
            >
              Agent anlegen
            </Button>
          }
        >
          Noch keine Agents.
        </EmptyState>
      )}
      {[...mine, ...others].map((agent) => {
        const owner = agent.ownerId ? byId.get(agent.ownerId) : undefined;
        return (
          <article
            key={agent.id}
            className="rounded-card border border-line bg-surface/60 px-3 pt-3 pb-1.5"
          >
            <header className="flex items-center gap-3 px-2 pb-2">
              <Avatar actor={agent} size="md" />
              <div className="min-w-0 flex-1">
                <p className="truncate font-mono text-[14px] text-text">
                  {agent.handle}
                </p>
                <p className="truncate text-meta text-text-3">
                  {agent.name !== agent.handle && <>{agent.name} · </>}
                  {owner && owner.id !== me.id
                    ? `gehört ${owner.name}`
                    : owner
                      ? "gehört dir"
                      : "ohne Besitzer"}
                </p>
              </div>
            </header>
            <Tokens actor={agent.handle} />
          </article>
        );
      })}
      {adding ? (
        <NewAgent onDone={() => setAdding(false)} />
      ) : (
        visible.length > 0 && (
          <Button
            variant="ghost"
            icon={<IconPlus />}
            shortcut="agent.new"
            onClick={() => setAdding(true)}
            className="self-start"
          >
            Agent anlegen
          </Button>
        )
      )}
    </div>
  );
}

function NewAgent({ onDone }: { onDone: () => void }) {
  const me = useMe();
  const client = useQueryClient();
  const [handle, setHandle] = useState(`claude-${me.handle}`);
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const handleId = useId();
  const nameId = useId();
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (!handlePattern.test(handle)) return setError(handleRule);
    setBusy(true);
    setError(null);
    try {
      await op("agent.create", {
        handle,
        ...(name.trim() ? { name: name.trim() } : {}),
      });
      await client.invalidateQueries({ queryKey: opKey("actor.list") });
      onDone();
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      onSubmit={submit}
      className="flex flex-col gap-3 rounded-card border border-line-strong bg-white/[0.02] p-4"
    >
      <div className="grid grid-cols-2 gap-3 max-sm:grid-cols-1">
        <div className="flex flex-col gap-1.5">
          <label htmlFor={handleId} className="text-meta text-text-2">
            Kürzel
          </label>
          <Input
            id={handleId}
            autoFocus
            value={handle}
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            onChange={(event) =>
              setHandle(event.target.value.toLowerCase().replace(/\s/g, "-"))
            }
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.stopPropagation();
                onDone();
              }
            }}
            className="font-mono text-[14px]"
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <label htmlFor={nameId} className="text-meta text-text-2">
            Name <span className="text-text-3">(optional)</span>
          </label>
          <Input
            id={nameId}
            value={name}
            maxLength={120}
            placeholder="Claude Code auf dem Laptop"
            onChange={(event) => setName(event.target.value)}
          />
        </div>
      </div>
      <FieldMessage>{error}</FieldMessage>
      <div className="flex justify-end gap-2">
        <Button variant="ghost" onClick={onDone}>
          Abbrechen
        </Button>
        <Button type="submit" disabled={busy || !handle}>
          Anlegen
        </Button>
      </div>
    </form>
  );
}
