import { useT } from "../i18n";
import type { Project } from "../tasks/model";
import { Button } from "../ui/Button";
import { IconClose, IconTeam } from "../ui/icons";
import { useSeenBy } from "./seen-by";
import { openShare } from "./share";

/**
 * After a project was made: who sees it now, and the way to share it. Stands
 * where the form stood until it is closed. Without a project it is the empty
 * live region that the sentence is announced in.
 */
export function MadeProject({
  project,
  parent,
  onClose,
}: {
  project?: Project;
  parent?: Project;
  onClose: () => void;
}) {
  const t = useT();
  const seen = useSeenBy(project);
  const sentence = (name: string, { who, alone, follows }: typeof seen & {}) =>
    parent && follows
      ? t("groups.madeSub", { project: name, parent: parent.name })
      : who.length
        ? t("groups.madeShared", { project: name, who: who.join(", ") })
        : alone
          ? t("groups.onlyYou")
          : t("groups.made", { project: name });
  return (
    <div role="status">
      {project && (
        <div className="mb-3 flex flex-wrap items-center gap-x-3 gap-y-2 rounded-card border border-line bg-raised py-2 pr-2 pl-4 text-meta text-text-2">
          <span className="min-w-0 flex-1 basis-56 [overflow-wrap:anywhere]">
            {seen && sentence(project.name, seen)}
          </span>
          {seen && (
            <Button
              size="sm"
              icon={<IconTeam size={14} />}
              aria-label={t("groups.shareProject", { project: project.name })}
              onClick={() => openShare(project)}
            >
              {t("groups.share")}
            </Button>
          )}
          <Button
            size="sm"
            variant="ghost"
            square
            icon={<IconClose size={12} />}
            aria-label={t("common.close")}
            onClick={onClose}
          />
        </div>
      )}
    </div>
  );
}
