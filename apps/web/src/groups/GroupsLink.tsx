import { Link } from "@tanstack/react-router";
import { useT } from "../i18n";
import { IconChevron } from "../ui/icons";

/**
 * The way in, among the workspace settings of its owner. Leaving the page closes
 * the settings; closing them by hand would go back and cancel the way here.
 */
export function GroupsLink() {
  const t = useT();
  return (
    <Link
      to="/groups"
      className="flex min-h-12 items-center justify-between gap-4 rounded-control text-body"
    >
      <span>
        <span className="block font-medium text-text">{t("groups.title")}</span>
        <span className="block text-meta text-text-2">{t("groups.hint")}</span>
      </span>
      <IconChevron className="shrink-0 text-text-2" />
    </Link>
  );
}
