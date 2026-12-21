import { createIsomorphicFn } from "@tanstack/react-start";
import type { Language } from "../i18n";
import { opQuery } from "../lib/api";
import { onboardingPrompt } from "../server/http.server";

/** Every agent, the switched-off ones too: they can be switched back on. */
export const allAgentsQuery = opQuery("actor.list", {
  kind: "agent",
  disabled: true,
});

export const tokensQuery = (actor?: string) =>
  opQuery("token.list", actor ? { actor } : {});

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
