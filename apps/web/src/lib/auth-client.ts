import { oauthProviderClient } from "@better-auth/oauth-provider/client";
import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { emailOTPClient, magicLinkClient } from "better-auth/client/plugins";
import { createAuthClient } from "better-auth/react";
import { removeLocalPushOnSignOut } from "../settings/push-device";

// oauthProviderClient carries a pending agent authorization (the signed query
// on /login) through the sign-in, so Better Auth continues it afterwards.
export const authClient = createAuthClient({
  plugins: [emailOTPClient(), magicLinkClient(), oauthProviderClient()],
});

/**
 * Signs out and forgets everything cached for this user, so neither Back nor
 * a restored page can show their data again.
 */
export function useSignOut() {
  const client = useQueryClient();
  const navigate = useNavigate();
  return async () => {
    let timeout: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([
      removeLocalPushOnSignOut().catch(() => undefined),
      new Promise<void>((resolve) => {
        timeout = setTimeout(resolve, 1000);
      }),
    ]).finally(() => clearTimeout(timeout));
    await authClient.signOut();
    await navigate({ to: "/login", replace: true });
    client.clear();
  };
}
