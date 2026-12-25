import { useNavigate, useSearch } from "@tanstack/react-router";
import { useT } from "../i18n";
import { PageColumn, PageHeader } from "../shell/PageHeader";
import { GroupsScreen } from "./GroupsScreen";

/** The groups as a page of their own, with the whole width for many groups. */
export function GroupsPage() {
  const t = useT();
  const place = useSearch({ from: "/_app/groups" });
  const navigate = useNavigate();
  return (
    <PageColumn wide className="ml-auto! mr-auto">
      <PageHeader title={t("groups.title")} meta={t("groups.hint")} />
      <GroupsScreen
        start={place}
        onPlace={(next) =>
          void navigate({
            to: "/groups",
            search: next,
            replace: true,
            resetScroll: false,
          })
        }
      />
    </PageColumn>
  );
}
