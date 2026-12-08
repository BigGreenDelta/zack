import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  type Access,
  accessLabels,
  accessLevels,
  suggestedCapabilities,
} from "@zack/core/access";
import { useId, useState } from "react";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { Button } from "../ui/Button";
import { toast } from "../ui/Toast";

type Connection = {
  id: string;
  agent: string;
  agentName: string;
  owner: string;
  client: string | null;
  verifiedHost: string | null;
  access: Access | null;
  createdAt: string;
  lastUsedAt: string | null;
  expiresAt: string | null;
  capabilities: string[];
};

const until = (iso: string) =>
  new Date(iso).toLocaleDateString("de-DE", { day: "numeric", month: "short" });

/**
 * Everything connected by browser approval, as a plain list: who, from where,
 * since when, last use and access, each changeable or disconnectable.
 */
export function Connections() {
  const me = useMe();
  const client = useQueryClient();
  const { data } = useQuery(opQuery("connection.list", {}));
  const [confirmAll, setConfirmAll] = useState(false);
  const rows = (data ?? []) as Connection[];
  const refresh = () =>
    client.invalidateQueries({ queryKey: opKey("connection.list") });
  const run = async (action: Promise<unknown>, done?: string) => {
    try {
      await action;
      if (done) toast.success(done);
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      await refresh();
    }
  };
  const mine = rows.filter((row) => row.owner === me.handle);
  if (!rows.length)
    return (
      <p className="px-1 text-meta text-text-2">
        Noch nichts verbunden. Kopiere oben den Prompt in deinen Agent.
      </p>
    );
  return (
    <div className="flex flex-col gap-2">
      <ul className="glass-tile flex flex-col divide-y divide-line rounded-[18px] px-4">
        {rows.map((row) => (
          <li
            key={row.id}
            className="flex flex-wrap items-center gap-x-3 gap-y-2 py-3"
          >
            <div className="min-w-0 flex-1 basis-[220px]">
              <p className="truncate text-body text-text">
                {row.client ?? row.agentName}{" "}
                <span className="font-mono text-meta text-text-2">
                  @{row.agent}
                </span>
              </p>
              <p className="text-meta text-text-2" suppressHydrationWarning>
                {row.verifiedHost ? `${row.verifiedHost} · ` : ""}
                verbunden {timeAgo(row.createdAt)}
                {row.lastUsedAt
                  ? ` · zuletzt ${timeAgo(row.lastUsedAt)}`
                  : " · noch nicht benutzt"}
                {row.expiresAt ? ` · bis ${until(row.expiresAt)}` : ""}
                {row.owner !== me.handle ? ` · von @${row.owner}` : ""}
              </p>
              <Capabilities
                row={row}
                save={(capabilities) =>
                  run(op("connection.update", { id: row.id, capabilities }))
                }
              />
            </div>
            <label className="sr-only" htmlFor={`access-${row.id}`}>
              Rechte von @{row.agent}
            </label>
            <select
              id={`access-${row.id}`}
              value={row.access ?? "read"}
              onChange={(event) =>
                void run(
                  op("connection.update", {
                    id: row.id,
                    access: event.target.value as Access,
                  }),
                  "Rechte geändert",
                )
              }
              className="h-10 rounded-control bg-fill-1 px-2 text-meta text-text"
            >
              {accessLevels.map((level) => (
                <option key={level} value={level}>
                  {accessLabels[level].title}
                </option>
              ))}
            </select>
            <Button
              size="sm"
              onClick={() =>
                void run(
                  op("connection.revoke", { id: row.id }),
                  `@${row.agent} getrennt`,
                )
              }
            >
              Trennen
            </Button>
          </li>
        ))}
      </ul>
      {mine.length > 1 && (
        <Button
          variant="ghost"
          size="sm"
          className="self-start"
          onClick={() => {
            if (!confirmAll) return setConfirmAll(true);
            setConfirmAll(false);
            void run(
              op("connection.revoke", { all: true }),
              "Alle deine Agents getrennt",
            );
          }}
          onBlur={() => setConfirmAll(false)}
        >
          {confirmAll
            ? `Wirklich alle ${mine.length} trennen?`
            : "Alle trennen"}
        </Button>
      )}
    </div>
  );
}

/** What the agent can do from this machine: free words, editable inline. */
function Capabilities({
  row,
  save,
}: {
  row: Connection;
  save: (capabilities: string[]) => Promise<unknown>;
}) {
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  const list = useId();
  if (!editing)
    return (
      <button
        type="button"
        onClick={() => {
          setText(row.capabilities.join(", "));
          setEditing(true);
        }}
        className="mt-1 text-left text-meta text-text-2 underline decoration-white/20 underline-offset-2"
      >
        Kann: {row.capabilities.join(" · ") || "nichts angegeben"}
      </button>
    );
  return (
    <form
      className="mt-1 flex gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        setEditing(false);
        void save(
          text
            .split(",")
            .map((item) => item.trim())
            .filter(Boolean),
        );
      }}
    >
      <label className="sr-only" htmlFor={`${list}-input`}>
        Was @{row.agent} von hier aus kann, mit Komma getrennt
      </label>
      <input
        id={`${list}-input`}
        list={list}
        value={text}
        onChange={(event) => setText(event.target.value)}
        className="h-9 min-w-0 flex-1 rounded-control bg-fill-1 px-2 text-meta text-text"
      />
      <datalist id={list}>
        {suggestedCapabilities.map((item) => (
          <option key={item} value={`${text ? `${text}, ` : ""}${item}`} />
        ))}
      </datalist>
      <Button size="sm" type="submit">
        Sichern
      </Button>
    </form>
  );
}
