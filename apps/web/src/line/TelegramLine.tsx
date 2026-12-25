import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useEffect, useId, useState } from "react";
import { useCopy } from "../agents/copy";
import { SecretOnce } from "../agents/Tokens";
import { slot, useLanguage, useT } from "../i18n";
import { errorText, op, opQuery } from "../lib/api";
import { Toggle } from "../settings/Toggle";
import { timeAgo } from "../tasks/model";
import { Button, ButtonLink } from "../ui/Button";
import { FieldMessage, Input } from "../ui/Input";
import { IconCheck, IconCopy } from "../ui/icons";
import { toast } from "../ui/Toast";

/** Also refreshed by the live stream, as every operation. */
const lineQuery = opQuery("line.show", {});
const linkMinutes = 10;
const defaultMorning = "08:30";

/** Runs one change after the other and shows what Zack says about it. */
function useChange() {
  const client = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async (change: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await change();
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      await client.invalidateQueries({ queryKey: lineQuery.queryKey });
      setBusy(false);
    }
  };
  return { busy, error, run };
}

/** Every member's own chat with their agent, in their settings. */
export function TelegramLine() {
  const t = useT();
  const titleId = useId();
  const { busy, error, run } = useChange();
  const { copied, copy } = useCopy();
  const [link, setLink] = useState<string | null>(null);
  const { data, error: loadError } = useQuery({
    ...lineQuery,
    refetchInterval: link ? 5000 : false,
  });
  const account = data?.account;
  // The link is used up, or its time is over.
  useEffect(() => {
    if (!link) return;
    if (account) return setLink(null);
    const timer = setTimeout(() => setLink(null), linkMinutes * 60_000);
    return () => clearTimeout(timer);
  }, [link, account]);

  let body: ReactNode = null;
  if (account && data.settings)
    body = (
      <>
        <div className="flex min-h-10 items-center justify-between gap-3">
          <span className="min-w-0 break-words text-body font-medium text-text">
            {t("line.connectedAs", {
              account: account.username
                ? `${account.name} (@${account.username})`
                : account.name,
            })}
          </span>
          <Button
            variant="ghost"
            disabled={busy}
            onClick={() =>
              void run(async () => {
                await op("line.disconnect", {});
                toast(t("line.disconnected"));
              })
            }
          >
            {t("line.disconnect")}
          </Button>
        </div>
        <LineSettings settings={data.settings} agents={data.agents} />
      </>
    );
  else if (link)
    body = (
      <>
        <div className="flex flex-wrap gap-2">
          <ButtonLink
            variant="primary"
            href={link}
            target="_blank"
            rel="noreferrer"
          >
            {t("line.open")}
          </ButtonLink>
          <Button
            icon={copied ? <IconCheck /> : <IconCopy />}
            onClick={() => void copy(link)}
          >
            {copied ? t("agentsConnect.copied") : t("line.copyLink")}
          </Button>
        </div>
        <p className="text-meta text-text-2">
          {t("line.openHint", { minutes: linkMinutes })}
        </p>
      </>
    );
  else if (data?.bot)
    body = (
      <Button
        className="self-start"
        disabled={busy}
        onClick={() =>
          void run(async () => {
            const { timeZone } = Intl.DateTimeFormat().resolvedOptions();
            setLink((await op("line.connect", { timeZone })).link);
          })
        }
      >
        {t("line.connect")}
      </Button>
    );
  else if (data)
    body = <p className="text-meta text-text-2">{t("line.noBot")}</p>;

  return (
    <section aria-labelledby={titleId} className="flex flex-col gap-3">
      <div>
        <h3
          id={titleId}
          className="pb-1 text-eyebrow font-semibold text-text-3"
        >
          {t("line.title")}
        </h3>
        <p className="text-meta text-text-2">{t("line.hint")}</p>
      </div>
      {body}
      <p className="text-[12px] text-text-3">{t("line.privacy")}</p>
      <FieldMessage>
        {error ?? (loadError ? errorText(loadError) : null)}
      </FieldMessage>
    </section>
  );
}

type Shown = Awaited<ReturnType<typeof op<"line.show">>>;

/** Who answers, when cards come, and the morning list. */
function LineSettings({
  settings,
  agents,
}: {
  settings: NonNullable<Shown["settings"]>;
  agents: Shown["agents"];
}) {
  const t = useT();
  const id = useId();
  const { busy, error, run } = useChange();
  const change = (input: Parameters<typeof op<"line.update">>[1]) =>
    void run(() => op("line.update", input));
  const listens = agents.some(({ listened }) => listened);
  const agentText = ({ online, listened }: Shown["agents"][number]) =>
    online
      ? "line.agentOnline"
      : listened
        ? "line.agentOffline"
        : "line.agentNever";

  return (
    <>
      {listens ? (
        <label className="flex flex-col gap-1.5">
          <span className="text-meta font-medium text-text-2">
            {t("line.agent")}
          </span>
          <select
            className="select-field well min-h-11 w-full min-w-0 rounded-xl pr-9 pl-3 text-base"
            value={settings.agent ?? ""}
            disabled={busy}
            onChange={(event) => change({ agent: event.target.value })}
          >
            {agents.map((agent) => (
              <option
                key={agent.handle}
                value={agent.handle}
                disabled={!agent.listened}
              >
                {t(agentText(agent), { name: agent.name })}
              </option>
            ))}
          </select>
        </label>
      ) : (
        <p className="text-meta text-text-2">
          {t("line.noListener", { command: slot })
            .split(slot)
            .flatMap((part, index) =>
              index === 0
                ? [part]
                : [
                    <code key="command" className="font-mono text-[12px]">
                      zack line
                    </code>,
                    part,
                  ],
            )}
        </p>
      )}
      <div className="flex flex-col gap-1.5">
        <div className="grid grid-cols-2 gap-3">
          <Time
            id={`${id}-from`}
            label={t("line.from")}
            value={settings.from}
            onChange={(from) => change({ from })}
          />
          <Time
            id={`${id}-to`}
            label={t("line.to")}
            value={settings.to}
            onChange={(to) => change({ to })}
          />
        </div>
        <p className="text-[12px] text-text-3">
          {t("line.hoursHint", { zone: settings.timeZone })}
        </p>
      </div>
      <Toggle
        label={t("line.morning")}
        hint={t("line.morningHint")}
        checked={settings.morning !== null}
        busy={busy}
        onChange={(on) => change({ morning: on ? defaultMorning : null })}
      />
      {settings.morning !== null && (
        <div className="grid grid-cols-2 gap-3">
          <Time
            id={`${id}-morning`}
            label={t("line.morningAt")}
            value={settings.morning}
            onChange={(morning) => change({ morning })}
          />
        </div>
      )}
      <FieldMessage>{error}</FieldMessage>
    </>
  );
}

/** A time of day, saved when the person leaves the field. */
function Time({
  id,
  label,
  value,
  onChange,
}: {
  id: string;
  label: string;
  value: string;
  onChange: (value: string) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <label htmlFor={id} className="text-meta font-medium text-text-2">
        {label}
      </label>
      <Input
        id={id}
        type="time"
        required
        value={draft ?? value}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={() => {
          if (draft && draft !== value) onChange(draft);
          setDraft(null);
        }}
      />
    </div>
  );
}

/** The bot's credential, among the workspace settings of its owner. */
export function TelegramBot() {
  const t = useT();
  const language = useLanguage();
  const { data } = useQuery(lineQuery);
  const { busy, error, run } = useChange();
  const [secret, setSecret] = useState<string | null>(null);
  const credential = data?.credential;
  if (!credential) return null;
  const { madeAt, seenAt, connected } = credential;
  const { bot } = data;
  const ago = (at: string) => timeAgo(at, undefined, language);
  const status = !madeAt
    ? null
    : !bot
      ? t("line.botNever", { when: ago(madeAt) })
      : connected
        ? t("line.botOnline", { bot })
        : t("line.botOffline", { bot, when: ago(seenAt ?? madeAt) });

  return (
    <div className="flex flex-col gap-2 py-2">
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <div className="min-w-0 flex-1 basis-60">
          <span className="block text-body font-medium text-text">
            {t("line.bot")}
          </span>
          <span className="block text-meta text-text-2">
            {t("line.botHint")}
          </span>
          {madeAt && (
            <span className="mt-1 block text-meta text-text-2">
              {t("line.botReplaceHint")}
            </span>
          )}
          {status && (
            <span className="mt-1 block text-[13px] text-text-3">{status}</span>
          )}
        </div>
        <Button
          disabled={busy}
          onClick={() =>
            void run(async () => {
              setSecret((await op("line.credential", {})).secret);
            })
          }
        >
          {t(madeAt ? "line.botReplace" : "line.botMake")}
        </Button>
      </div>
      {secret && (
        <SecretOnce token={secret} bot onDone={() => setSecret(null)} />
      )}
      <FieldMessage>{error}</FieldMessage>
    </div>
  );
}
