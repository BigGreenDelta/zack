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
        { title: "Zack" },
      ],
      links: [
        { rel: "stylesheet", href: styles },
        { rel: "icon", href: "/favicon.svg", type: "image/svg+xml" },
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
