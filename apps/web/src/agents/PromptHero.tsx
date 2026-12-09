import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createIsomorphicFn } from "@tanstack/react-start";
import { pairingMinutes, pairingPrompt } from "@zack/core/pairing";
import { useEffect, useRef, useState } from "react";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { onboardingPrompt } from "../server/http.server";
import { copyTick, playSound } from "../settings/sound";
import { Button } from "../ui/Button";
import { IconCheck, IconCopy } from "../ui/icons";
import { toast } from "../ui/Toast";

/**
 * `GET /api/v1/onboarding.prompt`: the generic link (approval in the
 * browser), for prompts that get forwarded. Rendered with the page.
 */
const loadLink = createIsomorphicFn()
  .server(async () => {
    const response = onboardingPrompt(new Request("http://localhost/"));
    const result = await response.json();
    return result.data.link as string;
  })
  .client(async () => {
    const response = await fetch("/api/v1/onboarding.prompt");
    const result = await response.json();
    if (!response.ok || !result?.ok) throw new Error("prompt");
    return result.data.link as string;
  });
export const promptQuery = {
  queryKey: ["onboarding.link"] as const,
  queryFn: () => loadLink(),
  staleTime: Number.POSITIVE_INFINITY,
};

type Paired = { id: string; expiresAt: string };
type Row = {
  id: string;
  agent: string;
  client: string | null;
  agentName: string;
  pairing: string | null;
};

/** A fresh single-use prompt; copying it is the approval. */
async function freshPrompt() {
  const made = await op("connection.pair", {});
  const prompt =
    made.prompt ?? pairingPrompt(window.location.origin, made.code);
  return { prompt, paired: { id: made.id, expiresAt: made.expiresAt } };
}

/**
 * Copies text that is still being fetched. Safari only allows the clipboard
 * inside the click, so the pending text goes in as a promise there.
 */
async function copyPending(text: Promise<string>) {
  if (typeof ClipboardItem !== "undefined" && navigator.clipboard?.write) {
    try {
      await navigator.clipboard.write([
        new ClipboardItem({
          "text/plain": text.then(
            (value) => new Blob([value], { type: "text/plain" }),
          ),
        }),
      ]);
      return;
    } catch (error) {
      // Firefox has no promised items; a fetch failure must surface as is.
      await text;
      if (!(error instanceof TypeError)) throw error;
    }
  }
  await navigator.clipboard.writeText(await text);
}

/**
 * The handshake with agents: one chrome button copies a prompt with a
 * single-use code (ten minutes, work access). The agent connects without
 * asking anything; the new connection appears here at once, with "not me".
 */
export function PromptHero() {
  const { data: link } = useQuery(promptQuery);
  const queries = useQueryClient();
  const [paired, setPaired] = useState<Paired | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const waiting = !!paired && Date.parse(paired.expiresAt) > now;
  const { data } = useQuery({
    ...opQuery("connection.list", {}),
    // The live stream refetches at once; this only covers a lost stream.
    refetchInterval: waiting ? 4_000 : false,
  });
  // Once something is connected, connecting another is one line.
  const compact = !paired && ((data ?? []) as Row[]).length > 0;
  const made = paired
    ? ((data ?? []) as Row[]).find((row) => row.pairing === paired.id)
    : undefined;
  useEffect(() => {
    if (!paired || made) return;
    const tick = setInterval(() => setNow(Date.now()), 15_000);
    return () => clearInterval(tick);
  }, [paired, made]);

  const copy = async () => {
    setBusy(true);
    const fresh = freshPrompt();
    try {
      await copyPending(fresh.then(({ prompt }) => prompt));
      setPaired((await fresh).paired);
      setNow(Date.now());
      copyTick();
      setCopied(true);
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setCopied(false), 1600);
    } catch (error) {
      const failed = await fresh.then(
        () => null,
        (reason: unknown) => reason,
      );
      playSound("error");
      toast.error(
        failed
          ? errorText(failed)
          : "Kopieren nicht möglich. Versuch es noch einmal.",
      );
      if (!failed) console.error(error);
    } finally {
      setBusy(false);
    }
  };

  const disconnect = async (row: Row) => {
    try {
      await op("connection.revoke", { id: row.id });
      playSound("success");
      toast.success(`@${row.agent} ist getrennt.`);
      setPaired(null);
    } catch (error) {
      playSound("error");
      toast.error(errorText(error));
    } finally {
      await queries.invalidateQueries({ queryKey: opKey("connection.list") });
    }
  };

  const button = (
    <Button
      variant="primary"
      size={compact ? "md" : "lg"}
      animateMetal
      disabled={busy}
      icon={copied ? <IconCheck /> : <IconCopy />}
      onClick={copy}
      className={compact ? "relative shrink-0" : "relative min-w-[200px]"}
    >
      {copied
        ? "Kopiert"
        : paired
          ? "Neuen Prompt kopieren"
          : "Prompt kopieren"}
    </Button>
  );
  if (compact)
    return (
      <section
        aria-labelledby="connect"
        className="glass-tile flex flex-wrap items-center gap-x-4 gap-y-3 rounded-[18px] px-4 py-3"
      >
        <h2
          id="connect"
          className="min-w-0 flex-1 basis-[240px] text-body text-text"
        >
          Noch einen Agent verbinden{" "}
          <span className="text-text-2">
            · Prompt kopieren, ihm geben, fertig.
          </span>
        </h2>
        {button}
      </section>
    );

  return (
    <section
      aria-labelledby="connect"
      className="schimmer-ring relative flex flex-col items-center gap-5 rounded-[24px] bg-[radial-gradient(90%_70%_at_50%_0%,rgb(167_139_250/0.22),rgb(111_157_255/0.08)_55%,transparent_80%),linear-gradient(180deg,rgb(255_255_255/0.06),rgb(255_255_255/0.03))] px-6 pt-10 pb-6 text-center [--schimmer-width:1px] max-sm:px-4 max-sm:pt-8"
    >
      <div className="relative flex flex-col gap-2">
        <h2
          id="connect"
          className="text-[26px] leading-[31px] font-semibold tracking-[-0.02em] text-text"
        >
          Einen Agent verbinden
        </h2>
        <p className="mx-auto max-w-[460px] text-body text-text-2">
          Kopier den Prompt und gib ihn deinem Agent. Das Kopieren ist die
          Freigabe: Er richtet sich selbst ein und fragt dich nichts.
        </p>
      </div>
      {button}
      <div
        aria-live="polite"
        className="relative flex min-h-6 flex-col items-center gap-2"
      >
        {made ? (
          <>
            <p className="text-body text-text">
              <IconCheck className="mr-1 inline size-4 align-[-2px]" />
              {made.client ?? made.agentName} ist verbunden als{" "}
              <span className="font-mono">@{made.agent}</span> · Mitarbeiten
            </p>
            <Button size="sm" onClick={() => disconnect(made)}>
              Nicht ich? Trennen
            </Button>
          </>
        ) : waiting ? (
          <p className="text-meta text-text-2">
            Gilt {pairingMinutes} Minuten und für einen Agent. Sobald er sich
            verbindet, siehst du ihn hier.
          </p>
        ) : paired ? (
          <p className="text-meta text-text-2">
            Dieser Prompt ist abgelaufen. Kopier einen neuen.
          </p>
        ) : null}
      </div>
      <p className="relative max-w-[460px] text-meta text-text-2">
        Für jemand anderen oder zum Weitergeben: der allgemeine Link, dort
        bestätigst du per Klick.{" "}
        <code className="font-mono text-text select-all">{link ?? "…"}</code>
        <br />
        Dein Agent zeigt dir einen Code?{" "}
        <Link
          to="/verbinden"
          className="-my-3 inline-block rounded-control px-1 py-3 font-medium text-text underline decoration-white/35 underline-offset-4 outline-none focus-visible:outline-2 focus-visible:outline-strom hover-fine:decoration-white/70"
        >
          Code eingeben
        </Link>
      </p>
    </section>
  );
}
