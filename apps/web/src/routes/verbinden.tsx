import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link } from "@tanstack/react-router";
import { type Access, accessLabels, accessLevels } from "@zack/core/access";
import { fieldLimits } from "@zack/core/text-limits";
import { type FormEvent, useEffect, useId, useState } from "react";
import { useT } from "../i18n";
import { ApiError, errorText, op, opQuery } from "../lib/api";
import { useSignOut } from "../lib/auth-client";
import { timeAgo } from "../tasks/model";
import { Button } from "../ui/Button";
import { FieldMessage, Input } from "../ui/Input";
import { Wordmark } from "../ui/Wordmark";

type Search = { user_code?: string };

/**
 * The consent page for agents: a device link (`?user_code=`) from `zack
 * connect`, or a browser authorization from an MCP client (Better Auth's
 * signed query). Without either, it asks for the code the agent printed.
 */
export const Route = createFileRoute("/verbinden")({
  validateSearch: (search: Record<string, unknown>): Search =>
    typeof search.user_code === "string" ? { user_code: search.user_code } : {},
  headers: () => ({ "Cache-Control": "no-store" }),
  head: () => ({ meta: [{ title: "Agent verbinden · Zack" }] }),
  component: Verbinden,
});

const spans = [
  { days: 1, label: "1 Tag" },
  { days: 30, label: "30 Tage" },
  { days: 90, label: "90 Tage" },
  { days: null, label: "Ohne Ende" },
] as const;

function Shell({ children }: { children: React.ReactNode }) {
  return (
    <main className="relative grid min-h-dvh place-items-start justify-items-center overflow-x-hidden px-4 pt-[calc(var(--safe-top)+28px)] pb-[calc(var(--safe-bottom)+28px)] sm:place-items-center">
      <div className="relative flex w-full max-w-[460px] flex-col items-center">
        <Wordmark height={36} className="mb-6" />
        <div className="glass-sheet rim relative flex w-full flex-col rounded-[28px] p-6 max-sm:p-5">
          {children}
        </div>
      </div>
    </main>
  );
}

function Verbinden() {
  const { user_code: code } = Route.useSearch();
  const [query, setQuery] = useState<string | null>(null);
  // A browser authorization arrives with Better Auth's signed query.
  useEffect(() => {
    const search = window.location.search;
    setQuery(/[?&]sig=/.test(search) ? search.slice(1) : "");
  }, []);
  const me = useQuery({ ...opQuery("me", {}), retry: false });
  const signedOut =
    me.error instanceof ApiError && me.error.code === "unauthorized";
  useEffect(() => {
    if (!signedOut || query === null) return;
    // Back to this exact page after the e-mail code.
    const next = window.location.pathname + window.location.search;
    window.location.replace(`/login?next=${encodeURIComponent(next)}`);
  }, [signedOut, query]);
  if (query === null || me.isPending || signedOut)
    return (
      <Shell>
        <p className="text-body text-text-2">Einen Moment …</p>
      </Shell>
    );
  if (!code && !query) return <EnterCode />;
  return (
    <Consent
      request={code ? { code } : { authorization: query }}
      name={me.data?.name ?? ""}
    />
  );
}

/** For a link opened elsewhere: type the code the agent showed. */
function EnterCode() {
  const [value, setValue] = useState("");
  const id = useId();
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const clean = value.replace(/[^a-z0-9]/gi, "").toUpperCase();
    if (clean.length >= 6)
      window.location.assign(`/verbinden?user_code=${clean}`);
  };
  return (
    <Shell>
      <form onSubmit={submit} className="flex flex-col gap-3">
        <h1 className="text-[24px] leading-[29px] font-semibold tracking-[-0.02em]">
          Agent verbinden
        </h1>
        <p className="text-body text-text-2">
          Gib den Code ein, den dein Agent dir geschickt hat.
        </p>
        <label htmlFor={id} className="sr-only">
          Code
        </label>
        <Input
          id={id}
          autoFocus
          autoComplete="one-time-code"
          autoCapitalize="characters"
          placeholder="ABCD-EFGH"
          value={value}
          onChange={(event) => setValue(event.target.value)}
          data-own-size=""
          className="h-14 rounded-[16px] text-center font-mono text-[22px] tracking-[0.2em]"
        />
        <Button type="submit" variant="primary" size="lg" wide>
          Weiter
        </Button>
      </form>
    </Shell>
  );
}

type RequestRef = { code: string } | { authorization: string };

function Consent({ request, name }: { request: RequestRef; name: string }) {
  const signOut = useSignOut();
  const t = useT();
  const [wrongAccount, setWrongAccount] = useState(false);
  const info = useQuery({
    ...opQuery("connection.request", request),
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
  });
  const [agent, setAgent] = useState<string>("");
  const [agentName, setAgentName] = useState("");
  const [access, setAccess] = useState<Access>("work");
  const [days, setDays] = useState<number | null>(90);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState<null | {
    approved: boolean;
    handle?: string;
  }>(null);
  useEffect(() => {
    if (!info.data) return;
    setAgent(info.data.currentAgent ?? "");
    setAgentName(info.data.suggestedName);
    setAccess(info.data.access);
    setDays(info.data.days);
  }, [info.data]);
  const nameId = useId();

  if (info.error)
    return (
      <Shell>
        <h1 className="text-[24px] leading-[29px] font-semibold">
          Das klappt so nicht
        </h1>
        <p className="mt-2 text-body text-text-2">{errorText(info.error)}</p>
        <Link
          to="/agents"
          className="mt-5 text-meta font-semibold text-strom underline-offset-2"
        >
          Zu den Agents
        </Link>
      </Shell>
    );
  if (!info.data)
    return (
      <Shell>
        <p className="text-body text-text-2">Anfrage wird geladen …</p>
      </Shell>
    );
  const data = info.data;
  if (done)
    return (
      <Shell>
        <h1 className="text-[24px] leading-[29px] font-semibold">
          {done.approved ? "Verbunden" : "Abgelehnt"}
        </h1>
        <p className="mt-2 text-body text-text-2">
          {done.approved
            ? `Der Agent arbeitet jetzt als @${done.handle}. Du kannst dieses Fenster schließen, er macht von selbst weiter.`
            : "Der Agent bekommt keinen Zugang. Du kannst dieses Fenster schließen."}
        </p>
        <Link
          to="/agents"
          className="mt-5 text-meta font-semibold text-strom underline-offset-2"
        >
          Verbindungen ansehen
        </Link>
      </Shell>
    );
  if (data.status !== "pending")
    return (
      <Shell>
        <h1 className="text-[24px] leading-[29px] font-semibold">
          Schon entschieden
        </h1>
        <p className="mt-2 text-body text-text-2">
          Diese Anfrage wurde bereits{" "}
          {data.status === "approved" ? "bestätigt" : "abgelehnt"}.
        </p>
      </Shell>
    );

  const decide = async (decision: "approve" | "decline") => {
    setBusy(true);
    setError("");
    try {
      const result = await op("connection.decide", {
        ...request,
        decision,
        ...(decision === "approve"
          ? {
              access,
              days: days as 1 | 30 | 90 | null,
              ...(agent ? { agent } : { name: agentName.trim() || undefined }),
            }
          : {}),
      });
      if (result.redirect) {
        window.location.assign(result.redirect);
        return;
      }
      setDone({
        approved: result.decision === "approved",
        handle: "agent" in result ? result.agent?.handle : undefined,
      });
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  };

  const claimed = data.verifiedHost
    ? `geprüft: ${data.verifiedHost}`
    : "Angabe des Agents, nicht geprüft";
  const code = "code" in request ? request.code : null;
  return (
    <Shell>
      <h1 className="text-[24px] leading-[29px] font-semibold tracking-[-0.02em]">
        Agent verbinden?
      </h1>
      <p className="mt-2 text-body text-text">
        <span className="font-semibold">
          {data.clientName ?? "Ein unbenannter Agent"}
        </span>{" "}
        möchte mit deinem Zack arbeiten.
      </p>
      {data.replacementAgent && agent === data.replacementAgent && (
        <p className="mt-2 text-meta text-text-2">
          {t("agentsConnect.replacesConnection")}
        </p>
      )}
      <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-meta text-text-2">
        <dt>Absender</dt>
        <dd className="min-w-0 break-words">{claimed}</dd>
        {data.requestedAt && (
          <>
            <dt>Angefragt</dt>
            <dd suppressHydrationWarning>
              {timeAgo(data.requestedAt)}
              {data.ip ? ` · von ${data.ip}` : ""}
            </dd>
          </>
        )}
        {code && (
          <>
            <dt>Code</dt>
            <dd className="font-mono tracking-[0.12em] text-text">
              {code.replace(/^(.{4})(.+)$/, "$1-$2")}
            </dd>
          </>
        )}
        <dt>Für</dt>
        <dd className="min-w-0 break-words">
          {name}{" "}
          <button
            type="button"
            onClick={() =>
              code ? setWrongAccount(!wrongAccount) : void signOut()
            }
            className="text-text-2 underline decoration-white/30 underline-offset-2"
          >
            {t("agentsConnect.wrongAccount")}
          </button>
        </dd>
      </dl>
      {wrongAccount && (
        <p role="status" className="mt-3 text-meta text-text-2">
          {t("agentsConnect.restartWrongAccount")}
        </p>
      )}
      <p className="relative mt-4 overflow-hidden rounded-card bg-fill-1 py-2.5 pr-3 pl-4 text-meta text-text shadow-[inset_0_0_0_1px_rgb(255_196_90/0.28)]">
        <span
          aria-hidden
          className="edge-bernstein absolute top-2.5 bottom-2.5 left-0 w-[3px] rounded-full"
        />
        Nicht von dir gestartet? Dann <strong>Ablehnen</strong>. Zack fragt nie
        nach Passwort oder Code im Chat.
      </p>

      <fieldset className="mt-5 flex flex-col gap-2">
        <legend className="mb-2 text-meta font-semibold text-text">
          Wer ist das?
        </legend>
        <label className="flex items-center gap-3 rounded-card bg-fill-1 px-3 py-2.5 has-checked:bg-fill-3">
          <input
            type="radio"
            name="agent"
            checked={agent === ""}
            onChange={() => setAgent("")}
            className="accent-[var(--color-strom)]"
          />
          <span className="text-body">Neuer Agent</span>
        </label>
        {agent === "" && (
          <div className="pl-1">
            <label htmlFor={nameId} className="sr-only">
              Name des Agents
            </label>
            <Input
              id={nameId}
              value={agentName}
              maxLength={fieldLimits.connectionName}
              placeholder={data.suggestedName}
              onChange={(event) => setAgentName(event.target.value)}
            />
          </div>
        )}
        {data.agents.map((item) => (
          <label
            key={item.handle}
            className="flex items-center gap-3 rounded-card bg-fill-1 px-3 py-2.5 has-checked:bg-fill-3"
          >
            <input
              type="radio"
              name="agent"
              checked={agent === item.handle}
              onChange={() => setAgent(item.handle)}
              className="accent-[var(--color-strom)]"
            />
            <span className="min-w-0 text-body break-words">
              {item.name} <span className="text-text-2">@{item.handle}</span>
            </span>
          </label>
        ))}
      </fieldset>

      <fieldset className="mt-5 flex flex-col gap-2">
        <legend className="mb-2 text-meta font-semibold text-text">
          Was darf er?
        </legend>
        {accessLevels.map((level) => (
          <label
            key={level}
            className="flex items-start gap-3 rounded-card bg-fill-1 px-3 py-2.5 has-checked:bg-fill-3"
          >
            <input
              type="radio"
              name="access"
              checked={access === level}
              onChange={() => setAccess(level)}
              className="mt-1 accent-[var(--color-strom)]"
            />
            <span className="min-w-0">
              <span className="block text-body">
                {accessLabels[level].title}
              </span>
              <span className="block text-meta text-text-2">
                {accessLabels[level].detail}
              </span>
            </span>
          </label>
        ))}
      </fieldset>

      <fieldset className="mt-5">
        <legend className="mb-2 text-meta font-semibold text-text">
          Wie lange?
        </legend>
        <div className="segmented w-full">
          {spans.map((span) => (
            <button
              key={span.label}
              type="button"
              aria-pressed={days === span.days}
              onClick={() => setDays(span.days)}
              className="segment flex-1 px-2 outline-none focus-visible:outline-solid"
            >
              {span.label}
            </button>
          ))}
        </div>
      </fieldset>

      <FieldMessage id="consent-error">{error}</FieldMessage>
      <div className="mt-6 grid grid-cols-2 gap-3">
        <Button
          size="lg"
          disabled={busy}
          onClick={() => void decide("decline")}
        >
          Ablehnen
        </Button>
        <Button
          variant="primary"
          size="lg"
          // An empty name takes the harness name on the server.
          disabled={busy}
          onClick={() => void decide("approve")}
        >
          Verbinden
        </Button>
      </div>
      <p className="mt-3 text-center text-[12.5px] text-text-3">
        Jederzeit änderbar oder trennbar unter Agents.
      </p>
    </Shell>
  );
}
