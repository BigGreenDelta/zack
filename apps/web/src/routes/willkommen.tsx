import { createFileRoute } from "@tanstack/react-router";
import { createServerFn } from "@tanstack/react-start";
import { AccessPage } from "../access/AccessPage";
import { access } from "../access/copy";
import {
  invitationSignIn,
  privatePage,
  welcomeInvitation,
} from "../server/auth.server";
import { Button, ButtonLink } from "../ui/Button";

const readInvitation = createServerFn({ method: "POST" })
  .validator((token: unknown) => (typeof token === "string" ? token : ""))
  .handler(({ data: token }) => welcomeInvitation(token));

/**
 * The invitation mail's button opens this page. Reading it changes nothing,
 * so a mail scanner that fetches the link uses nothing; the button posts the
 * token back and that POST signs the person in, once.
 */
export const Route = createFileRoute("/willkommen")({
  validateSearch: (search: Record<string, unknown>): { token?: string } =>
    typeof search.token === "string" ? { token: search.token } : {},
  loaderDeps: ({ search }) => ({ token: search.token ?? "" }),
  loader: ({ deps }) => readInvitation({ data: deps.token }),
  server: {
    handlers: {
      GET: ({ next }) => {
        privatePage();
        return next();
      },
      POST: ({ request }) => invitationSignIn(request),
    },
  },
  head: ({ loaderData }) => ({
    meta: [
      {
        title: `${access.welcome[loaderData?.language ?? "de"].title} · Zack`,
      },
      // As the response header (tokenReferrer in auth.server): the browser
      // must still name this origin on the button's POST.
      { name: "referrer", content: "same-origin" },
      { name: "robots", content: "noindex" },
    ],
  }),
  component: Welcome,
});

function Welcome() {
  const invitation = Route.useLoaderData();
  const { token } = Route.useSearch();
  const text = access.welcome[invitation?.language ?? "de"];
  if (!invitation || invitation.expired) {
    const login = invitation
      ? `/login?email=${encodeURIComponent(invitation.email)}`
      : "/login";
    return (
      <AccessPage title={invitation ? text.expiredTitle : text.usedTitle}>
        <p className="mt-1.5 mb-6 text-body text-text-2">
          {invitation ? text.expiredBody : text.usedBody}
        </p>
        <ButtonLink href={login} variant="primary" size="lg" className="w-full">
          {text.signIn}
        </ButtonLink>
      </AccessPage>
    );
  }
  return (
    <AccessPage title={text.title}>
      <p className="mt-1.5 mb-6 text-body text-text-2">
        {text.body(invitation.inviter)}
      </p>
      <form method="post" action="/willkommen">
        <input type="hidden" name="token" value={token} />
        <Button type="submit" variant="primary" size="lg" wide>
          {text.action}
        </Button>
      </form>
    </AccessPage>
  );
}
