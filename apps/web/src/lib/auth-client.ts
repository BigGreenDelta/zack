import { oauthProviderClient } from "@better-auth/oauth-provider/client";
import { emailOTPClient, magicLinkClient } from "better-auth/client/plugins";
import { createAuthClient } from "better-auth/react";

// oauthProviderClient carries a pending agent authorization (the signed query
// on /login) through the sign-in, so Better Auth continues it afterwards.
export const authClient = createAuthClient({
  plugins: [emailOTPClient(), magicLinkClient(), oauthProviderClient()],
});
