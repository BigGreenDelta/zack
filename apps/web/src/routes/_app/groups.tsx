import { createFileRoute } from "@tanstack/react-router";
import { t } from "@zack/i18n";
import { GroupsPage } from "../../groups/GroupsPage";
import { groupsPlace, groupsQuery } from "../../groups/model";

export const Route = createFileRoute("/_app/groups")({
  validateSearch: groupsPlace,
  // Refused for everyone but a workspace owner; the page says so.
  loader: ({ context: { queryClient } }) =>
    queryClient.query(groupsQuery).catch(() => null),
  head: ({ match }) => ({
    meta: [{ title: t(match.context.language, "groups.pageTitle") }],
  }),
  component: GroupsPage,
});
