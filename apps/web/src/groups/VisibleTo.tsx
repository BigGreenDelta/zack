import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useT } from "../i18n";
import { opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import type { Project } from "../tasks/model";
import { cx } from "../ui/cx";
import { metaLink } from "../ui/MetaLine";
import { Tooltip } from "../ui/Tooltip";

/** "Visible to: Founders" on the project page, for the workspace owner. */
export function VisibleTo({ project }: { project: Project }) {
  const t = useT();
  const me = useMe();
  const { data } = useQuery({
    ...opQuery("access.explain", { project: project.slug }),
    enabled:
      me.kind === "human" &&
      me.role === "owner" &&
      !project.id.startsWith("temp-"),
  });
  if (!data) return null;
  const people = data.people.filter(
    ({ kind, level }) => kind === "human" && level !== "none",
  );
  return (
    <Tooltip
      content={
        data.open
          ? t("groups.openToAll")
          : people.map(({ name }) => name).join(", ")
      }
    >
      <Link
        to="/groups"
        search={{ tab: "projects", project: project.slug }}
        data-own-enter
        className={cx(metaLink, "truncate")}
      >
        {t("groups.visibleTo", {
          who: data.open
            ? t("groups.everyone")
            : data.groups.map(({ name }) => name).join(", "),
        })}
      </Link>
    </Tooltip>
  );
}
