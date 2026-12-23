// Preloaded so text is set in the real face on first paint: a late swap
// rewraps headers on a phone and moves everything below them.
import sans from "@fontsource-variable/instrument-sans/files/instrument-sans-latin-wght-normal.woff2?url";
import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  HeadContent,
  Outlet,
  Scripts,
} from "@tanstack/react-router";
import { t } from "@zack/i18n";
import { useEffect } from "react";
import classicSheet from "../classic/classic.css?url";
import { LanguageProvider } from "../i18n";
import { languagePreload, requestLanguage } from "../i18n/request";
import { useKeyboardRoot } from "../keyboard/registry";
import { bindUiSound } from "../settings/sound";
import {
  lookScript,
  useRootView,
  ViewContext,
  viewAttributes,
} from "../settings/view";
import { requestChoices } from "../settings/view-request";
import glass from "../styles.css?url";
import { Toaster } from "../ui/Toast";
import { TooltipProvider } from "../ui/Tooltip";

// Installability and the offline page (public/sw.js caches nothing else).
const swScript = `if("serviceWorker"in navigator)addEventListener("load",()=>navigator.serviceWorker.register("/sw.js").catch(()=>{}))`;

export const Route = createRootRouteWithContext<{ queryClient: QueryClient }>()(
  {
    // The language is chosen once per request (see i18n/request.ts).
    beforeLoad: async ({ location }) => ({
      language: await requestLanguage(location.pathname),
      choices: requestChoices(),
    }),
    headers: ({ match }) => languagePreload(match.context.language),
    head: ({ match }) => ({
      meta: [
        { charSet: "utf-8" },
        {
          name: "viewport",
          content:
            "width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-content",
        },
        { name: "theme-color", content: "#0c0d10" },
        { name: "color-scheme", content: "dark light" },
        { name: "mobile-web-app-capable", content: "yes" },
        { name: "apple-mobile-web-app-capable", content: "yes" },
        { name: "apple-mobile-web-app-title", content: "Zack" },
        // The backdrop runs under the status bar; pages pad with the safe area.
        {
          name: "apple-mobile-web-app-status-bar-style",
          content: "black-translucent",
        },
        { name: "application-name", content: "Zack" },
        {
          name: "description",
          content: t(match.context.language, "root.tagline"),
        },
        { property: "og:title", content: "Zack" },
        {
          property: "og:description",
          content: t(match.context.language, "root.tagline"),
        },
        { property: "og:type", content: "website" },
        { property: "og:image", content: "/og.png" },
        { name: "twitter:card", content: "summary_large_image" },
        { title: "Zack" },
      ],
      links: [
        {
          rel: "preload",
          href: sans,
          as: "font",
          type: "font/woff2",
          crossOrigin: "anonymous",
        },
        { rel: "icon", href: "/favicon.svg", type: "image/svg+xml" },
        { rel: "icon", href: "/favicon.ico", sizes: "32x32" },
        {
          rel: "manifest",
          href: `/manifest.webmanifest?lang=${match.context.language}`,
        },
        { rel: "apple-touch-icon", href: "/icons/apple-touch-icon.png" },
      ],
    }),
    component: Root,
  },
);

function Root() {
  useKeyboardRoot();
  useEffect(() => bindUiSound(), []);
  const { language, choices } = Route.useRouteContext();
  const view = useRootView(choices);
  const classic = view.design === "classic";
  return (
    <html lang={language} {...viewAttributes(view)} suppressHydrationWarning>
      <head>
        <HeadContent />
        {/* Two designs, two sheets. The one that is off is fetched when the
            browser has nothing better to do, so a switch is instant. */}
        <link
          rel="stylesheet"
          data-sheet="glass"
          href={glass}
          media={classic ? "not all" : "all"}
        />
        <link
          rel="stylesheet"
          data-sheet="classic"
          href={classicSheet}
          media={classic ? "all" : "not all"}
        />
        {/* biome-ignore lint/security/noDangerouslySetInnerHtml: static inline script, no user input */}
        <script dangerouslySetInnerHTML={{ __html: lookScript }} />
        {/* biome-ignore lint/security/noDangerouslySetInnerHtml: static inline script, no user input */}
        <script dangerouslySetInnerHTML={{ __html: swScript }} />
      </head>
      <body>
        {/* What everything lies on: liquid chrome, or Classic's two lights. */}
        <div className="backdrop" aria-hidden="true">
          {classic && (
            <>
              <i className="light-a" />
              <i className="light-b" />
            </>
          )}
        </div>
        <ViewContext.Provider value={view}>
          <LanguageProvider language={language}>
            <TooltipProvider>
              <Outlet />
            </TooltipProvider>
            <Toaster />
          </LanguageProvider>
        </ViewContext.Provider>
        <Scripts />
      </body>
    </html>
  );
}
