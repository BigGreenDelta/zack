import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createIsomorphicFn } from "@tanstack/react-start";
import { useEffect, useRef, useState } from "react";
import { type Language, useLanguage, useT } from "../i18n";
import { onboardingPrompt } from "../server/http.server";
import { copyTick, playSound } from "../settings/sound";
import { Button } from "../ui/Button";
import { IconCheck, IconCopy } from "../ui/icons";
import { toast } from "../ui/Toast";
import { OtherWays } from "./Connect";

/**
 * `GET /api/v1/onboarding.prompt`: the generic link (approval in the
 * browser), for prompts that get forwarded. Rendered with the page.
 */
const loadLink = createIsomorphicFn()
  .server(async (language: Language) => {
    const response = onboardingPrompt(
      new Request("http://localhost/", {
        headers: { "accept-language": language },
      }),
    );
    const result = await response.json();
    return result.data as { link: string; prompt: string };
  })
  .client(async (language: Language) => {
    const response = await fetch("/api/v1/onboarding.prompt", {
      headers: { "accept-language": language },
    });
    const result = await response.json();
    if (!response.ok || !result?.ok) throw new Error("prompt");
    return result.data as { link: string; prompt: string };
  });
export const promptQuery = (language: Language) => ({
  queryKey: ["onboarding.link", language] as const,
  queryFn: () => loadLink(language),
  staleTime: Number.POSITIVE_INFINITY,
});

export function PromptHero() {
  const t = useT();
  const { data } = useQuery(promptQuery(useLanguage()));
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
      playSound("error");
      toast.error(t("agentsConnect.copyError"));
    }
  };

  return (
    <section
      aria-labelledby="connect"
      className="glass-tile flex flex-col gap-3 rounded-panel p-4"
    >
      <div className="flex flex-wrap items-center gap-x-6 gap-y-4">
        <div className="min-w-0 flex-1 basis-72">
          <h2 id="connect" className="text-title font-semibold text-text">
            {t("agentsConnect.title")}
          </h2>
          <p className="mt-0.5 text-meta text-text-2">
            {t("agentsConnect.instructions")}
          </p>
        </div>
        <Button
          variant="primary"
          disabled={!data}
          icon={copied ? <IconCheck /> : <IconCopy />}
          onClick={copy}
          className="h-bar min-w-[168px] max-sm:w-full"
        >
          {t(copied ? "agentsConnect.copied" : "agentsConnect.copy")}
        </Button>
      </div>
      <p className="text-meta text-text-2">
        {t("agentsConnect.shareLink")}{" "}
        <code className="font-mono text-[12.5px] text-text wrap-anywhere select-all">
          {data?.link}
        </code>
        <br />
        {t("agentsConnect.codeQuestion")}{" "}
        <Link
          to="/verbinden"
          className="-my-3 inline-block rounded-control py-3 font-medium text-text underline decoration-contrast/35 underline-offset-4 outline-none focus-visible:outline-solid hover-fine:decoration-contrast/70"
        >
          {t("agentsConnect.enterCode")}
        </Link>
      </p>
      <OtherWays />
    </section>
  );
}
