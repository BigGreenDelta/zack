import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createIsomorphicFn } from "@tanstack/react-start";
import { onboardingPrompt } from "../server/http.server";
import { copyTick } from "../settings/sound";
import { Button } from "../ui/Button";
import { IconCheck, IconCopy } from "../ui/icons";
import { useCopy } from "./copy";

/**
 * `GET /api/v1/onboarding.prompt`: the bare link every agent gets. Rendered
 * with the page, so the hero has its final height at first paint.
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

/**
 * The handshake with agents: one chrome button copies the bare link (with a
 * short tick), the link itself stays visible below.
 */
export function PromptHero() {
  const { data: prompt } = useQuery(promptQuery);
  const { copied, copy } = useCopy();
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
          Gib deinem Agent diesen Link. Er richtet sich selbst ein, du
          bestätigst einmal pro Rechner. Kein Schlüssel, kein Passwort.
        </p>
      </div>
      <Button
        variant="primary"
        size="lg"
        animateMetal
        disabled={!prompt}
        icon={copied ? <IconCheck /> : <IconCopy />}
        onClick={async () => {
          if (prompt && (await copy(prompt))) copyTick();
        }}
        className="relative min-w-[200px]"
      >
        <span aria-live="polite">{copied ? "Kopiert" : "Link kopieren"}</span>
      </Button>
      <p className="relative text-meta text-text-2">
        Dein Agent zeigt dir einen Code?{" "}
        <Link
          to="/verbinden"
          className="-my-3 inline-block rounded-control px-1 py-3 font-medium text-text underline decoration-white/35 underline-offset-4 outline-none focus-visible:outline-2 focus-visible:outline-strom hover-fine:decoration-white/70"
        >
          Code eingeben
        </Link>
      </p>
      <code className="well relative max-w-full overflow-x-auto rounded-[14px] px-4 py-2.5 font-mono text-[14px] whitespace-nowrap text-text select-all">
        {prompt ?? "\u00a0"}
      </code>
    </section>
  );
}
