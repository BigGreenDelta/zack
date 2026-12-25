import { useQuery } from "@tanstack/react-query";
import { useT } from "../i18n";
import { opQuery } from "../lib/api";
import type { Project } from "../tasks/model";
import { cx } from "../ui/cx";
import { metaLink } from "../ui/MetaLine";
import { Tooltip } from "../ui/Tooltip";
import { useRights } from "./rights";
import { openShare } from "./share";

/**
 * "Visible to: Founders" on the project page, and the way to change it: for
 * the workspace owner and an Admin of the project.
 */
export function VisibleTo({ project }: { project: Project }) {
  const t = useT();
  const { mayShare } = useRights();
  const { data } = useQuery({
    ...opQuery("access.explain", { project: project.slug }),
    enabled: mayShare(project),
  });
  if (!data || !mayShare(project)) return null;
  const people = data.people.filter(
    ({ kind, level }) => kind === "human" && level !== "none",
  );
  const groups = data.groups
    .filter(({ level }) => level !== "none")
    .map(({ name }) => name);
  return (
    <Tooltip content={people.map(({ name }) => name).join(", ")}>
      <button
        type="button"
        onClick={() => openShare(project)}
        data-own-enter
        className={cx(metaLink, "truncate")}
      >
        {data.open || groups.length
          ? t("groups.visibleTo", {
              who: [...(data.open ? [t("groups.everyone")] : []), ...groups]
                .slice(0, 3)
                .join(", "),
            })
          : t("groups.unsharedShare")}
      </button>
    </Tooltip>
  );
}
