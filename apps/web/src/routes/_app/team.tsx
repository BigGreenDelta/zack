import { createFileRoute } from "@tanstack/react-router";
import { t as translate } from "@zack/i18n";
import { Team } from "../../classic/Team";
import { useClassic } from "../../settings/view";
import { Room } from "../../team/Room";

/** The team: a room in the new design, a list in Classic. */
export const Route = createFileRoute("/_app/team")({
  head: ({ match }) => ({
    meta: [
      { title: translate(match.context.language, "webRoutes.teamPageTitle") },
    ],
  }),
  component: () => (useClassic() ? <Team /> : <Room />),
});
