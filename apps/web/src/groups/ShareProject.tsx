import { useEffect, useState } from "react";
import { useT } from "../i18n";
import { Dialog } from "../ui/Dialog";
import { ProjectAccess } from "./ProjectAccess";
import { type Shared, shareWith } from "./share";

/** The dialog "Who sees this project", opened from anywhere (share.ts). */
export function ShareProject() {
  const t = useT();
  const [open, setOpen] = useState(false);
  /** Kept while the dialog closes. */
  const [project, setProject] = useState<Shared>();
  useEffect(
    () =>
      shareWith((next) => {
        setProject(next);
        setOpen(true);
      }),
    [],
  );
  return (
    <Dialog
      open={open}
      onOpenChange={setOpen}
      title={t("groups.explainTitle", { project: project?.name ?? "" })}
      className="sm:w-[min(460px,calc(100vw-32px))]"
    >
      {project && <ProjectAccess key={project.slug} project={project} />}
    </Dialog>
  );
}
