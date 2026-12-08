import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { emailOTPClient } from "better-auth/client/plugins";
import { createAuthClient } from "better-auth/react";
import { removeLocalPushOnSignOut } from "../settings/push-device";

export const authClient = createAuthClient({ plugins: [emailOTPClient()] });

/**
 * Signs out and forgets everything cached for this user, so neither Back nor
 * a restored page can show their data again.
 */
export function useSignOut() {
  const client = useQueryClient();
  const navigate = useNavigate();
  return async () => {
    await removeLocalPushOnSignOut().catch(() => undefined);
    await authClient.signOut();
    await navigate({ to: "/login", replace: true });
    client.clear();
  };
}
