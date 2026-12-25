import { useT } from "../i18n";
import { openSettingsAt } from "../settings/settings-place";
import { useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { IconTeam } from "../ui/icons";

/** On the Projects page: the way to who sees what, for the workspace owner. */
export function GroupsButton() {
  const t = useT();
  const me = useMe();
  return me.kind === "human" && me.role === "owner" ? (
    <Button
      icon={<IconTeam size={14} />}
      onClick={() => openSettingsAt("groups")}
    >
      {t("groups.title")}
    </Button>
  ) : null;
}
