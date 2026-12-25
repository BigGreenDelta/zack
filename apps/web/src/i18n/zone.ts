import { createIsomorphicFn } from "@tanstack/react-start";
import { getCookie } from "@tanstack/react-start/server";

const browserZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;

/**
 * The reader's time zone: the browser's own. A page the server renders takes
 * it from the cookie the browser left (`rememberZone`), so the first paint and
 * the browser agree. Without one it is the workspace's zone.
 */
export const readerZone = createIsomorphicFn()
  .server((): string => {
    const workspace = process.env.ZACK_TZ ?? "Europe/Berlin";
    try {
      const zone = getCookie("zack_tz");
      if (!zone) return workspace;
      Intl.DateTimeFormat("en", { timeZone: zone });
      return zone;
    } catch {
      // No request, or a cookie that names no zone.
      return workspace;
    }
  })
  .client(browserZone);

/** Tells the server this browser's zone for the next page it renders. */
export function rememberZone() {
  // biome-ignore lint/suspicious/noDocumentCookie: a cookie the server reads
  document.cookie = `zack_tz=${browserZone()}; path=/; max-age=31536000; samesite=lax`;
}
