import { useState } from "react";
import { useT } from "../i18n";
import { useProjects } from "../shell/data";
import type { Project } from "../tasks/model";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { useProjectActions } from "./data";
import { type Placement, planPlacement } from "./placement";

export function MoveProject({
  source,
  close,
}: {
  source: Project;
  close: () => void;
}) {
  const t = useT();
  const { list } = useProjects();
  const { move } = useProjectActions();
  const targets = list.filter(
    (p) => p.id !== source.id && !p.id.startsWith("temp-"),
  );
  const [slug, setSlug] = useState(targets[0]?.slug);
  const [place, setPlace] = useState<Placement>("before");
  const target = targets.find((p) => p.slug === slug);
  const reason = target && planPlacement(list, source, target, place).refused;
  return (
    <Dialog
      open
      title={t("webProjects.move")}
      onOpenChange={(open) => !open && close()}
    >
      <div className="grid gap-3 p-4">
        <select
          aria-label={t("webProjects.position")}
          value={place}
          onChange={(e) => setPlace(e.target.value as Placement)}
        >
          {(["before", "inside", "after"] as const).map((p) => (
            <option key={p} value={p}>
              {t(`webProjects.${p}`)}
            </option>
          ))}
        </select>
        <select
          aria-label={t("nav.projects")}
          value={slug}
          onChange={(e) => setSlug(e.target.value)}
        >
          {targets.map((p) => (
            <option key={p.id} value={p.slug}>
              {p.name} ({p.slug})
            </option>
          ))}
        </select>
        {reason && <p>{t(reason)}</p>}
        <Button
          disabled={!target || !!reason}
          onClick={() => {
            if (target) void move(source.slug, target.slug, place);
            close();
          }}
        >
          {t("webProjects.move")}
        </Button>
      </div>
    </Dialog>
  );
}
