import { createFileRoute } from "@tanstack/react-router";
import { AccessPage } from "../access/AccessPage";
import { access } from "../access/copy";
import { linkSignIn, privatePage } from "../server/auth.server";
import { ButtonLink } from "../ui/Button";

/**
 * The sign-in link from the mail. Only the browser that asked for it signs in
 * (see linkSignIn); a mail scanner, another device or a forwarded mail gets
 * this page and leaves the link unused.
 */
export const Route = createFileRoute("/login_/link")({
  server: {
    handlers: {
      GET: async ({ request, next }) => {
        const signedIn = await linkSignIn(request);
        if (signedIn) return signedIn;
        privatePage();
        return next();
      },
    },
  },
  head: () => ({
    meta: [
      { title: `${access.link.title} · Zack` },
      { name: "referrer", content: "no-referrer" },
      { name: "robots", content: "noindex" },
    ],
  }),
  component: LinkElsewhere,
});

function LinkElsewhere() {
  return (
    <AccessPage title={access.link.title}>
      <p className="mt-1.5 mb-6 text-body text-text-2">{access.link.body}</p>
      <ButtonLink href="/login" variant="primary" size="lg" className="w-full">
        {access.link.action}
      </ButtonLink>
    </AccessPage>
  );
}
