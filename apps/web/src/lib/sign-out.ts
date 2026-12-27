import { useQueryClient } from "@tanstack/react-query";
import { clearWords } from "../drafts/localWords";
import { removeLocalPushOnSignOut } from "../settings/push-device";

/**
 * Signs out and forgets everything cached for this user, so neither Back nor
 * a restored page can show their data again.
 */
export function useSignOut() {
  const client = useQueryClient();
  return async () => {
    let timeout: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([
      removeLocalPushOnSignOut().catch(() => undefined),
      new Promise<void>((resolve) => {
        timeout = setTimeout(resolve, 1000);
      }),
    ]).finally(() => clearTimeout(timeout));
    // Only leaving needs the auth library, so the app does not carry it.
    const { authClient } = await import("./auth-client");
    await authClient.signOut();
    clearWords();
    client.clear();
    // A new document: the login page is worded for the browser again, not for
    // the person who just left.
    window.location.replace("/login");
  };
}
