import { useQuery } from "@tanstack/react-query";
import { copyTick } from "../settings/sound";
import { Button } from "../ui/Button";
import { IconCheck, IconCopy } from "../ui/icons";
import { useCopy } from "./copy";

/** `GET /api/v1/onboarding.prompt`: the three lines an agent needs. */
export const promptQuery = {
  queryKey: ["onboarding.prompt"] as const,
  queryFn: async () => {
    const response = await fetch("/api/v1/onboarding.prompt");
    const result = await response.json();
    if (!response.ok || !result?.ok) throw new Error("prompt");
    return result.data.prompt as string;
  },
  staleTime: Number.POSITIVE_INFINITY,
};

/**
 * The handshake with agents: one chrome button copies the onboarding prompt
 * (with a short tick), the prompt itself stays visible below.
 */
export function PromptHero() {
  const { data: prompt } = useQuery(promptQuery);
  const { copied, copy } = useCopy();
  return (
    <section
      aria-labelledby="connect"
      className="flex flex-col items-center gap-5 rounded-panel border border-line bg-[radial-gradient(120%_90%_at_50%_0%,rgb(255_255_255/0.045),transparent_70%)] px-6 pt-10 pb-6 text-center max-sm:px-4 max-sm:pt-8"
    >
      <div className="flex flex-col gap-2">
        <h2 id="connect" className="text-panel font-medium text-text">
          Einen Agent verbinden
        </h2>
        <p className="mx-auto max-w-[460px] text-body text-text-2">
          Füge den Prompt in Claude Code, Codex oder Grok ein. Der Agent liest
          die Anleitung, richtet sich ein und fragt dich nach einem Token.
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
        className="min-w-[200px]"
      >
        <span aria-live="polite">{copied ? "Kopiert" : "Prompt kopieren"}</span>
      </Button>
      <pre className="w-full max-w-[620px] overflow-x-auto rounded-card border border-line bg-[#0d1015] px-4 py-3.5 text-left font-mono text-[12.5px] leading-6 whitespace-pre-wrap text-text-2 select-all">
        {prompt ?? "\n\n"}
      </pre>
    </section>
  );
}
