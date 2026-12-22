import { createFileRoute } from "@tanstack/react-router";
import { t as translate } from "@zack/i18n";
import { Start } from "../../tasks/Start";

/**
 * The pile's own address: links in notifications, mails and Slack open it
 * with `?r=<request>`. The frame draws the pile beside the tasks
 * (`inbox/Pile.tsx`); on a phone this page is the pile alone.
 */
export const Route = createFileRoute("/_app/inbox")({
  validateSearch: (search: Record<string, unknown>): { r?: string } =>
    typeof search.r === "string" && /^[a-f0-9-]{36}$/i.test(search.r)
      ? { r: search.r }
      : {},
  head: ({ match }) => ({
    meta: [{ title: translate(match.context.language, "webInbox.pageTitle") }],
  }),
  component: () => <Start keyboard={false} />,
});
