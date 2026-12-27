import { useT } from "../i18n";
import { useActors, useMe } from "../shell/data";

export function HandleHint({ handle }: { handle: string }) {
  const t = useT();
  const me = useMe();
  const { aliases } = useActors();
  const reclaim = aliases?.some(
    (alias) => alias.handle === handle && alias.ownerId === me.id,
  );
  return (
    <p className="text-[12px] text-text-3">
      {reclaim
        ? t("settings.reclaimHandle", { handle })
        : t("settings.handleHint")}
    </p>
  );
}
