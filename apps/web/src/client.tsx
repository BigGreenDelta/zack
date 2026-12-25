import { StartClient } from "@tanstack/react-start/client";
import { StrictMode, startTransition } from "react";
import { hydrateRoot } from "react-dom/client";
import { requestLanguage } from "./i18n/request";
import { rememberZone } from "./i18n/zone";

// The page's messages are their own download and have to be here before the
// first render.
await requestLanguage(location.pathname);
rememberZone();

startTransition(() => {
  hydrateRoot(
    document,
    <StrictMode>
      <StartClient />
    </StrictMode>,
  );
});
