import { useT } from "../i18n";
import type { Project } from "../tasks/model";
import { cx } from "../ui/cx";
import { metaLink } from "../ui/MetaLine";
import { Tooltip } from "../ui/Tooltip";
import { useSeenBy } from "./seen-by";
import { openShare } from "./share";

const few = 3;

/**
 * "Visible to: Founders" on the project page, and the way to change it: for
 * the workspace owner and an Admin of the project. Of many groups the first
 * are named and the others counted; the hint and the dialog name them all.
 */
export function VisibleTo({ project }: { project: Project }) {
  const t = useT();
  const seen = useSeenBy(project);
  if (!seen) return null;
  const { who, people, alone } = seen;
  const names = who.slice(0, few).join(", ");
  return (
    <Tooltip
      content={
        <span>
          {who.length > few && <span className="block">{who.join(", ")}</span>}
          {people.join(", ")}
        </span>
      }
    >
      <button
        type="button"
        onClick={() => openShare(project)}
        data-own-enter
        className={cx(metaLink, "truncate")}
      >
        {who.length > few
          ? t("groups.visibleToMore", { names, count: who.length - few })
          : who.length
            ? t("groups.visibleTo", { who: names })
            : t(alone ? "groups.shareThis" : "groups.unsharedShare")}
      </button>
    </Tooltip>
  );
}
