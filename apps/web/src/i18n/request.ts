import { createIsomorphicFn, createServerOnlyFn } from "@tanstack/react-start";
import {
  deleteCookie,
  getCookie,
  getRequestHeaders,
  getRequestUrl,
  setCookie,
} from "@tanstack/react-start/server";
import { workspaceLanguage } from "@zack/core";
import {
  isLanguage,
  type Language,
  loadAllLanguages,
  loadLanguage,
  resolveLanguage,
} from "@zack/i18n";
import { sessionIdentity } from "../server/auth.server";
import { getRuntime } from "../server/runtime.server";
import { documentLanguage } from "./index";

/**
 * The language of this request, in this order: `?lang=xx` (kept in a cookie
 * so a screenshot script can walk the app in one language; `?lang=auto`
 * forgets it), the person's own choice, the workspace default, the language
 * the browser last used here, the browser's `Accept-Language`, English.
 */
const resolveOnServer = createServerOnlyFn(async (): Promise<Language> => {
  const url = getRequestUrl();
  const asked = url.searchParams.get("lang");
  if (asked === "auto") deleteCookie("zack_lang_force", { path: "/" });
  else if (isLanguage(asked))
    setCookie("zack_lang_force", asked, { path: "/", sameSite: "lax" });
  let own: string | null | undefined;
  let workspace: string | undefined;
  try {
    const headers = getRequestHeaders();
    if (headers.get("cookie")) {
      const identity = await sessionIdentity(headers, false, true);
      if (identity) {
        own = identity.actor.language;
        workspace = await workspaceLanguage((await getRuntime()).db);
      }
    }
  } catch {
    // Not signed in, or the database is not ready: fall through to the browser.
  }
  return readLanguage(own, workspace, asked);
});

// Pages that compare stored text with its original in either language:
// built-in playbooks and next steps, and why a meeting could not be read.
const comparesLanguages = /^\/(?:ideen|meetings)(?:\/|$)/;

/**
 * The page's language. In the browser it also waits for the messages: only
 * one language is downloaded, or both where a page compares them.
 */
export const requestLanguage = createIsomorphicFn()
  .server((_pathname?: string) => resolveOnServer())
  .client(async (pathname = "") => {
    const language = documentLanguage();
    await (comparesLanguages.test(pathname)
      ? loadAllLanguages()
      : loadLanguage(language));
    return language;
  });

/** Built file of each language's messages, filled in by the build (vite.config.ts). */
declare const __ZACK_LANGUAGE_CHUNKS__: Partial<Record<Language, string>>;

/** Lets the browser fetch the page's messages together with the app itself. */
export const languagePreload = createIsomorphicFn()
  .server((language: Language): Record<string, string> => {
    const file =
      typeof __ZACK_LANGUAGE_CHUNKS__ === "undefined"
        ? undefined
        : __ZACK_LANGUAGE_CHUNKS__[language];
    return file ? { Link: `<${file}>; rel=modulepreload` } : {};
  })
  .client((): Record<string, string> => ({}));

export const readLanguage = createServerOnlyFn(
  (
    own?: string | null,
    workspace?: string,
    asked = getRequestUrl().searchParams.get("lang"),
  ): Language =>
    resolveLanguage({
      forced: isLanguage(asked)
        ? asked
        : asked === "auto"
          ? null
          : getCookie("zack_lang_force"),
      own,
      workspace,
      browser:
        getCookie("zack_lang") ?? getRequestHeaders().get("accept-language"),
    }),
);
