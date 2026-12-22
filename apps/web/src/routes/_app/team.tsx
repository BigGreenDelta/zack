import { createFileRoute } from "@tanstack/react-router";
import { t as translate } from "@zack/i18n";
import { Room } from "../../team/Room";

/** The team room. */
export const Route = createFileRoute("/_app/team")({
  head: ({ match }) => ({
    meta: [
      { title: translate(match.context.language, "webRoutes.teamPageTitle") },
    ],
  }),
  component: Room,
});
