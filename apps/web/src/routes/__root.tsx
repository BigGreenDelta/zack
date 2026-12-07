import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  HeadContent,
  Outlet,
  Scripts,
} from "@tanstack/react-router";
import { useKeyboardRoot } from "../keyboard/registry";
import styles from "../styles.css?url";
import { Toaster } from "../ui/Toast";
import { TooltipProvider } from "../ui/Tooltip";

// Applies the collapsed rail before first paint, so it never jumps.
const railScript = `try{if(localStorage.getItem("zack.rail")==="collapsed")document.documentElement.dataset.rail="collapsed"}catch(e){}`;
// Installability and the offline page (public/sw.js caches nothing else).
const swScript = `if("serviceWorker"in navigator)addEventListener("load",()=>navigator.serviceWorker.register("/sw.js").catch(()=>{}))`;

export const Route = createRootRouteWithContext<{ queryClient: QueryClient }>()(
  {
    head: () => ({
      meta: [
        { charSet: "utf-8" },
        {
          name: "viewport",
          content: "width=device-width, initial-scale=1, viewport-fit=cover",
        },
        { name: "theme-color", content: "#090b0f" },
        { name: "color-scheme", content: "dark" },
        { name: "mobile-web-app-capable", content: "yes" },
        { name: "apple-mobile-web-app-capable", content: "yes" },
        { name: "apple-mobile-web-app-title", content: "Zack" },
        { name: "apple-mobile-web-app-status-bar-style", content: "black" },
        { title: "Zack" },
      ],
      links: [
        { rel: "stylesheet", href: styles },
        { rel: "icon", href: "/favicon.svg", type: "image/svg+xml" },
        { rel: "manifest", href: "/manifest.webmanifest" },
        { rel: "apple-touch-icon", href: "/icons/apple-touch-icon.png" },
      ],
    }),
    component: Root,
  },
);

function Root() {
  useKeyboardRoot();
  return (
    <html lang="de" suppressHydrationWarning>
      <head>
        <HeadContent />
        {/* biome-ignore lint/security/noDangerouslySetInnerHtml: static inline script, no user input */}
        <script dangerouslySetInnerHTML={{ __html: railScript }} />
        {/* biome-ignore lint/security/noDangerouslySetInnerHtml: static inline script, no user input */}
        <script dangerouslySetInnerHTML={{ __html: swScript }} />
      </head>
      <body>
        <TooltipProvider>
          <Outlet />
        </TooltipProvider>
        <Toaster />
        <Scripts />
      </body>
    </html>
  );
}
