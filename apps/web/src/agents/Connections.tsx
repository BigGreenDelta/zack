import { useQueryClient } from "@tanstack/react-query";
import {
  type Access,
  accessLevels,
  capabilityLimit,
  type HookState,
  hookHarnesses,
  suggestedCapabilities,
} from "@zack/core/access";
import { connectionName, connectionProgram } from "@zack/core/connection-name";
import { fieldLimits } from "@zack/core/text-limits";
import { translator } from "@zack/i18n";
import { useId, useState } from "react";
import { type PlainKey, useFormat, useLanguage, useT } from "../i18n";
import { errorText, op, opKey } from "../lib/api";
import { playSound } from "../settings/sound";
import { useMe } from "../shell/data";
import { useTaskKeyLookup } from "../tasks/key-index";
import { timeAgo } from "../tasks/model";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { Input } from "../ui/Input";
import { IconChevron } from "../ui/icons";
import { toast } from "../ui/Toast";
import { signInHash } from "./sign-in-links";

type Connection = {
  id: string;
  agent: string;
  agentName: string;
  owner: string;
  client: string | null;
  signInName?: string | null;
  verifiedHost: string | null;
  access: Access | null;
  createdAt: string;
  lastUsedAt: string | null;
  /** Set when the agent can no longer renew its access by itself. */
  lostAt?: string | null;
  expiresAt: string | null;
  capabilities: string[];
  wakeStatus?: string | null;
  wakeEnabled?: boolean;
  agentWakeEnabled?: boolean;
  sessions?: {
    id: string;
    session: string;
    harness: string;
    machine: string;
    state: string;
    lastSeen: string;
    taskNum?: number | null;
    wakes?: {
      id: string;
      at: string;
      kind: string;
      status: string;
      reasonCode: string;
      outputPath: string | null;
    }[];
  }[];
  hooks: Partial<Record<string, HookState>>;
  workFrom: "owner" | "anyone";
};

/** What a harness that does not run Zack's hooks yet needs from the person. */
const hookNotes: Record<Exclude<HookState, "ready">, PlainKey> = {
  review: "webAgents.hooksReview",
  unknown: "webAgents.hooksUnknown",
};

/** Fits three segments at 390 px; the full wording is the tooltip. */
const shortAccess: Record<Access, PlainKey> = {
  read: "webAgents.accessRead",
  work: "webAgents.accessWork",
  admin: "webAgents.accessAdmin",
};

/** The wording of `accessLabels` in @zack/core/access, for people. */
const accessText: Record<Access, { title: PlainKey; detail: PlainKey }> = {
  read: {
    title: "webAgents.accessReadTitle",
    detail: "webAgents.accessReadDetail",
  },
  work: { title: "webAgents.accessWork", detail: "webAgents.accessWorkDetail" },
  admin: {
    title: "webAgents.accessAdminTitle",
    detail: "webAgents.accessAdminDetail",
  },
};

/**
 * Suggestions are saved as they always were; only what is drawn is worded
 * for the viewer, on the suggestion and on a chip that holds one.
 */
const suggestionText: Record<(typeof suggestedCapabilities)[number], PlainKey> =
  {
    Shell: "webAgents.capabilityShell",
    "Browser mit deinen Logins": "webAgents.capabilityBrowser",
    "Computer bedienen": "webAgents.capabilityComputer",
    "E-Mails senden": "webAgents.capabilityEmail",
    "Code schreiben und testen": "webAgents.capabilityCoding",
  };

const english = translator("en");
const suggestionKeys = new Map<string, PlainKey>();
for (const item of suggestedCapabilities) {
  const key = suggestionText[item];
  suggestionKeys.set(item, key);
  suggestionKeys.set(english(key), key);
}

function useConnectionAction() {
  const client = useQueryClient();
  const refresh = () =>
    client.invalidateQueries({ queryKey: opKey("connection.list") });
  return async (action: Promise<unknown>, done?: string) => {
    try {
      await action;
      if (done) {
        playSound("success");
        toast.success(done);
      }
    } catch (error) {
      playSound("error");
      toast.error(errorText(error));
    } finally {
      await refresh();
    }
  };
}
export function Connections({
  rows,
  own,
  hasSettings,
}: {
  rows: Connection[];
  own: boolean;
  hasSettings?: boolean;
}) {
  const keyFor = useTaskKeyLookup();
  const t = useT();
  const language = useLanguage();
  const format = useFormat();
  const me = useMe();
  const run = useConnectionAction();
  const [saving, setSaving] = useState<Record<string, Access>>({});
  // Both agent settings use connection.update, through any one of its sign-ins.
  const first = rows[0];
  return (
    <section className="px-2 py-2 text-meta text-text-2">
      <h3 className="font-medium text-text">{t("webAgents.signIns")}</h3>
      {!first && (
        <p className="mt-1">
          {own ? (
            <a href="#connect" className="underline underline-offset-2">
              {t("webAgents.noSignIns")}
            </a>
          ) : (
            t("webAgents.noOtherSignIns")
          )}
        </p>
      )}
      {rows.map((row) => (
        <details
          key={row.id}
          id={signInHash(row.id)}
          className="group scroll-mt-24 open:well open:my-2 open:rounded-card open:px-3 open:pt-1.5"
        >
          <SignInSummary row={row} />
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2 pt-1.5 pb-3 [overflow-wrap:anywhere]">
            <div className="min-w-0 flex-1 basis-[220px]">
              <p className="text-meta text-text-2" suppressHydrationWarning>
                {[
                  row.client &&
                    row.client !== row.verifiedHost &&
                    row.verifiedHost,
                  t("webAgents.connectedWhen", {
                    when: timeAgo(row.createdAt, undefined, language),
                  }),
                  row.expiresAt &&
                    t("webAgents.expires", {
                      date: format.dayMonth(row.expiresAt),
                    }),
                  row.owner !== me.handle &&
                    t("webAgents.byOwner", { owner: row.owner }),
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </p>
              {row.lostAt && (
                <p className="text-meta text-glut">
                  {t("webAgents.connectionLost", {
                    date: format.dayMonth(row.lastUsedAt ?? row.createdAt),
                    harness:
                      row.signInName ??
                      (row.client
                        ? connectionProgram(row.client)
                        : row.agentName),
                  })}
                </p>
              )}
              {!row.lostAt && row.wakeStatus && (
                <p className="text-meta text-text-2">
                  {t("agentsConnect.wakeMode", { state: row.wakeStatus })}
                </p>
              )}
              {row.sessions?.map((session) => (
                <div key={session.id} className="text-meta text-text-2">
                  <span title={session.session}>
                    {t("agentsConnect.session", {
                      harness: session.harness,
                      machine: connectionName(session.machine, language),
                      state: session.state,
                      seen: format.clock(session.lastSeen),
                    })}{" "}
                    · <code>{session.session.slice(0, 12)}</code>
                  </span>
                  {session.taskNum ? ` · ${keyFor(session.taskNum)}` : ""}
                  {session.wakes?.map((wake) => (
                    <p key={wake.id}>
                      {t("agentsConnect.wake", {
                        at: format.clock(wake.at),
                        kind: wake.kind,
                        status: wake.reasonCode ?? wake.status,
                      })}
                      {wake.outputPath ? ` · ${wake.outputPath}` : ""}
                    </p>
                  ))}
                </div>
              ))}
              {row.owner === me.handle && (
                <label className={check}>
                  <input
                    type="checkbox"
                    className={box}
                    checked={row.wakeEnabled ?? true}
                    onChange={(event) =>
                      void run(
                        op("connection.update", {
                          id: row.id,
                          wakeEnabled: event.target.checked,
                        }),
                      )
                    }
                  />
                  {t("agentsConnect.machineWakes")}
                </label>
              )}
              {Object.entries(row.hooks ?? {}).map(([harness, state]) =>
                state && state !== "ready" ? (
                  <p key={harness} className="text-meta text-text">
                    {hookHarnesses[harness as keyof typeof hookHarnesses] ??
                      harness}
                    : {t(hookNotes[state])}
                  </p>
                ) : null,
              )}
              <Capabilities
                row={row}
                save={(capabilities) =>
                  run(op("connection.update", { id: row.id, capabilities }))
                }
              />
            </div>
            <div className="flex w-full flex-wrap items-center gap-2 sm:w-auto">
              <fieldset className="contents">
                <legend className="sr-only">
                  {t("webAgents.accessOf", { agent: row.agent })}
                </legend>
                <div
                  aria-busy={saving[row.id] !== undefined}
                  className="segmented min-w-min flex-1 sm:w-[270px] sm:flex-none"
                >
                  {accessLevels.map((level) => {
                    // Until the save and the refresh are done the control
                    // shows the chosen level and takes no further click:
                    // a click compared against the stale level was lost.
                    const shown = saving[row.id] ?? row.access;
                    return (
                      <button
                        key={level}
                        type="button"
                        aria-pressed={shown === level}
                        disabled={saving[row.id] !== undefined}
                        title={t(accessText[level].detail)}
                        onClick={() => {
                          if (shown === level) return;
                          setSaving((current) => ({
                            ...current,
                            [row.id]: level,
                          }));
                          void run(
                            op("connection.update", {
                              id: row.id,
                              access: level,
                            }),
                            `@${row.agent}: ${t(accessText[level].title)}`,
                          ).finally(() =>
                            setSaving(({ [row.id]: _done, ...rest }) => rest),
                          );
                        }}
                        className="segment flex-1 justify-center px-2 text-meta outline-none focus-visible:outline-solid disabled:cursor-wait"
                      >
                        {t(shortAccess[level])}
                      </button>
                    );
                  })}
                </div>
              </fieldset>
              <Button
                size="sm"
                onClick={() =>
                  void run(
                    op("connection.revoke", { id: row.id }),
                    t("webAgents.agentDisconnected", { agent: row.agent }),
                  )
                }
              >
                {t("webAgents.disconnect")}
              </Button>
            </div>
          </div>
        </details>
      ))}
      {(first || hasSettings) && (
        <h3 className="mt-2 border-t border-line pt-3 font-medium text-text">
          {t("webAgents.agentSettings")}
        </h3>
      )}
      {first && (
        <div className="flex flex-wrap gap-x-5">
          {first.owner === me.handle && (
            <label className={check}>
              <input
                type="checkbox"
                className={box}
                checked={first.agentWakeEnabled ?? true}
                onChange={(event) =>
                  void run(
                    op("connection.update", {
                      id: first.id,
                      agentWakeEnabled: event.target.checked,
                    }),
                  )
                }
              />
              {t("agentsConnect.agentWakes")}
            </label>
          )}
          {/* Shared work is a choice of the agent's person, never a default. */}
          <label className={check}>
            <input
              type="checkbox"
              className={box}
              checked={first.workFrom === "anyone"}
              onChange={(event) =>
                void run(
                  op("connection.update", {
                    id: first.id,
                    workFrom: event.target.checked ? "anyone" : "owner",
                  }),
                  t(
                    event.target.checked
                      ? "webAgents.startOthersToo"
                      : "webAgents.startOnlyYours",
                    { agent: first.agent },
                  ),
                )
              }
            />
            {t("webAgents.startsOthers")}
          </label>
        </div>
      )}
    </section>
  );
}
const check =
  "flex min-h-9 cursor-pointer items-center gap-2 pointer-coarse:min-h-11";
const box = "size-4 shrink-0 accent-[var(--color-strom)]";

function SignInSummary({ row }: { row: Connection }) {
  const language = useLanguage();
  const t = useT();
  const format = useFormat();
  const name =
    row.signInName ??
    (row.client
      ? connectionName(row.client, language)
      : (row.verifiedHost ?? row.agentName));
  const program =
    row.signInName ?? (row.client ? connectionProgram(row.client) : name);
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const client = useQueryClient();
  const me = useMe();
  const editable =
    me.kind === "human" && (me.handle === row.owner || me.role === "owner");
  const save = async () => {
    if (saving || !draft?.trim()) return;
    setSaving(true);
    try {
      await op("connection.update", { id: row.id, signInName: draft.trim() });
      await client.invalidateQueries({ queryKey: opKey("connection.list") });
      setDraft(null);
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setSaving(false);
    }
  };
  const when = row.lastUsedAt
    ? timeAgo(row.lastUsedAt, undefined, language)
    : null;
  const last = when
    ? t("webAgents.lastUsed", { when })
    : t("webAgents.notUsedYet");
  const compact = () => {
    if (!row.lastUsedAt) return t("webAgents.never");
    const minutes = (Date.now() - Date.parse(row.lastUsedAt)) / 60_000;
    if (minutes < 1) return t("dates.justNow");
    const short = (value: number, unit: string) =>
      format.number(Math.floor(value), {
        style: "unit",
        unit,
        unitDisplay: "narrow",
      });
    if (minutes < 60) return short(minutes, "minute");
    if (minutes < 1440) return short(minutes / 60, "hour");
    return short(minutes / 1440, "day");
  };
  return (
    <>
      <summary className="flex min-h-10 cursor-pointer list-none items-center gap-2 whitespace-nowrap group-open:rounded-control max-sm:gap-1.5 max-sm:text-[12px] pointer-coarse:min-h-11 [&::-webkit-details-marker]:hidden">
        <IconChevron
          size={12}
          aria-hidden="true"
          className="shrink-0 transition-transform duration-150 ease-[var(--ease-out)] group-open:rotate-90"
        />
        {draft !== null ? (
          <span className="flex-1">{t("webAgents.rename")}</span>
        ) : (
          <span
            className="flex min-w-0 flex-1 text-text group-open:block group-open:[overflow-wrap:anywhere] group-open:[&>span]:whitespace-normal"
            title={name}
          >
            <span className="truncate">{program}</span>
            {program !== name && (
              <span className="max-w-[60%] shrink-0 truncate whitespace-pre">
                {name.slice(program.length)}
              </span>
            )}
          </span>
        )}
        {row.lostAt ? (
          <span className="font-medium text-glut-ink">
            {t("webAgents.lost")}
          </span>
        ) : row.expiresAt ? (
          <span className="text-bernstein">
            {t("webAgents.expires", { date: format.dayMonth(row.expiresAt) })}
          </span>
        ) : null}
        <span className="max-sm:hidden" suppressHydrationWarning>
          {last}
        </span>
        <span className="sm:hidden" title={last} suppressHydrationWarning>
          {compact()}
        </span>
        <span className="rounded-full bg-fill-1 px-2 py-0.5 text-text">
          {row.access ? t(shortAccess[row.access]) : t("webAgents.noAccess")}
        </span>
      </summary>
      {editable &&
        (draft === null ? (
          <Button size="sm" variant="ghost" onClick={() => setDraft(name)}>
            {t("webAgents.rename")}
          </Button>
        ) : (
          <form
            className="flex flex-wrap items-center justify-end gap-2 py-1"
            onSubmit={(event) => {
              event.preventDefault();
              void save();
            }}
          >
            <Input
              autoFocus
              className="min-w-0 flex-1 basis-48"
              aria-label={t("webAgents.name")}
              value={draft}
              maxLength={fieldLimits.displayName}
              disabled={saving}
              onChange={(event) => setDraft(event.target.value)}
              onFocus={(event) => event.target.select()}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.stopPropagation();
                  setDraft(null);
                }
              }}
            />
            <Button
              size="sm"
              variant="ghost"
              disabled={saving}
              onClick={() => setDraft(null)}
            >
              {t("webAgents.cancel")}
            </Button>
            <Button
              size="sm"
              type="submit"
              disabled={saving || !draft.trim() || draft.trim() === name}
            >
              {t("webAgents.save")}
            </Button>
          </form>
        ))}
    </>
  );
}

export function DisconnectAll({ count }: { count: number }) {
  const t = useT();
  const run = useConnectionAction();
  const [confirmAll, setConfirmAll] = useState(false);
  if (count < 2) return null;
  return (
    <Button
      variant="ghost"
      size="sm"
      className="self-start"
      onClick={() => {
        if (!confirmAll) return setConfirmAll(true);
        setConfirmAll(false);
        void run(
          op("connection.revoke", { all: true }),
          t("webAgents.disconnectedAll"),
        );
      }}
      onBlur={() => setConfirmAll(false)}
    >
      {confirmAll
        ? t("webAgents.confirmDisconnectAll", { count })
        : t("webAgents.disconnectAll")}
    </Button>
  );
}

/** What the agent can do from this machine: plain words, editable inline. */
function Capabilities({
  row,
  save,
}: {
  row: Connection;
  save: (capabilities: string[]) => Promise<unknown>;
}) {
  const t = useT();
  const shown = (item: string) => {
    const key = suggestionKeys.get(item);
    return key ? t(key) : item;
  };
  const [draft, setDraft] = useState<string[] | null>(null);
  const [text, setText] = useState("");
  const input = useId();
  if (!draft)
    return (
      <div className="mt-2 flex flex-wrap items-center gap-1.5">
        {row.capabilities.length ? (
          row.capabilities.map((item) => <Chip key={item}>{shown(item)}</Chip>)
        ) : (
          <span className="text-meta text-text-3">
            {t("webAgents.noCapabilities")}
          </span>
        )}
        <Button
          size="sm"
          variant="ghost"
          aria-label={t("webAgents.editCapabilities", { agent: row.agent })}
          onClick={() => {
            setDraft(row.capabilities);
            setText("");
          }}
        >
          {t("webAgents.edit")}
        </Button>
      </div>
    );
  const add = (value: string) => {
    const item = value.trim().slice(0, capabilityLimit.length);
    if (item && !draft.includes(item) && draft.length < capabilityLimit.items)
      setDraft([...draft, item]);
    setText("");
  };
  const suggestions = suggestedCapabilities.filter(
    (item) =>
      !draft.some(
        (chosen) => suggestionKeys.get(chosen) === suggestionText[item],
      ),
  );
  return (
    <form
      className="well mt-2 flex flex-col gap-2.5 rounded-card p-3"
      onKeyDown={(event) => {
        if (event.key === "Escape") setDraft(null);
      }}
      onSubmit={(event) => {
        event.preventDefault();
        const next = text.trim() ? [...draft, text.trim()] : draft;
        setDraft(null);
        void save([...new Set(next)]);
      }}
    >
      <div className="flex flex-wrap gap-1.5">
        {draft.map((item) => (
          <button
            key={item}
            type="button"
            onClick={() => setDraft(draft.filter((other) => other !== item))}
            aria-label={t("webAgents.removeItem", { item: shown(item) })}
            className="inline-flex h-[30px] max-w-full items-center gap-1.5 rounded-full bg-fill-2 px-3 text-[13px] font-medium text-text shadow-[inset_0_0_0_1px_var(--color-line)] transition-transform duration-150 ease-[var(--ease-out)] active:scale-[0.97] hover-fine:bg-fill-3"
          >
            <span className="truncate">{shown(item)}</span>
            <span aria-hidden className="text-text-3">
              ×
            </span>
          </button>
        ))}
        {!draft.length && (
          <span className="py-1 text-meta text-text-3">
            {t("webAgents.nothingYet")}
          </span>
        )}
      </div>
      <label className="sr-only" htmlFor={input}>
        {t("webAgents.capabilitiesHere", { agent: row.agent })}
      </label>
      <input
        id={input}
        value={text}
        maxLength={capabilityLimit.length}
        placeholder={t("webAgents.capabilityPlaceholder")}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter" && text.trim()) {
            event.preventDefault();
            add(text);
          }
        }}
        className="h-10 min-w-0 rounded-control bg-fill-1 px-3 text-body text-text placeholder:text-text-3 focus-visible:outline-2 focus-visible:outline-strom"
      />
      {suggestions.length > 0 && (
        <div className="flex flex-wrap gap-1.5">
          {suggestions.map((item) => (
            <button
              key={item}
              type="button"
              onClick={() => add(item)}
              className="inline-flex h-[30px] items-center rounded-full px-3 text-[13px] font-medium text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] transition-transform duration-150 ease-[var(--ease-out)] active:scale-[0.97] hover-fine:bg-fill-2 hover-fine:text-text"
            >
              + {shown(item)}
            </button>
          ))}
        </div>
      )}
      <div className="flex justify-end gap-2">
        <Button size="sm" variant="ghost" onClick={() => setDraft(null)}>
          {t("webAgents.cancel")}
        </Button>
        <Button size="sm" type="submit">
          {t("webAgents.saveCapabilities")}
        </Button>
      </div>
    </form>
  );
}
