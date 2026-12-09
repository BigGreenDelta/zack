import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createIsomorphicFn } from "@tanstack/react-start";
import { useEffect, useRef, useState } from "react";
import { onboardingPrompt } from "../server/http.server";
import { copyTick } from "../settings/sound";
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
    return result.data as { link: string; prompt: string };
  })
  .client(async () => {
    const response = await fetch("/api/v1/onboarding.prompt");
    const result = await response.json();
    if (!response.ok || !result?.ok) throw new Error("prompt");
    return result.data as { link: string; prompt: string };
  });
export const promptQuery = {
  queryKey: ["onboarding.link"] as const,
  queryFn: () => loadLink(),
  staleTime: Number.POSITIVE_INFINITY,
};

export function PromptHero() {
  const { data } = useQuery(promptQuery);
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);

  const copy = async () => {
    if (!data) return;
    try {
      await navigator.clipboard.writeText(data.prompt);
      copyTick();
      setCopied(true);
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setCopied(false), 1600);
    } catch {
      toast.error("Kopieren nicht möglich. Versuch es noch einmal.");
    }
  };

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
          Füge den Prompt bei deinem Agent ein und bestätige ihn im Browser. Er
          richtet sich nach deinem Klick selbst ein.
        </p>
      </div>
      <Button
        variant="primary"
        size="lg"
        animateMetal
        disabled={!data}
        icon={copied ? <IconCheck /> : <IconCopy />}
        onClick={copy}
        className="relative min-w-[200px]"
      >
        {copied ? "Kopiert" : "Prompt kopieren"}
      </Button>
      <p className="relative max-w-[460px] text-meta text-text-2">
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
