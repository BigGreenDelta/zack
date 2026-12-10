import { useMutation, useQueryClient } from "@tanstack/react-query";
import type { OpInput } from "@zack/core";
import { useT } from "../i18n";
import { op } from "../lib/api";
import { useMe } from "../shell/data";

type Preset = OpInput<"agent.autonomy">["preset"];
const autonomyLabels: Record<Preset, string> = {
  self: "Alles selbst",
  safe: "Selbst, außer Geld bewegen und endgültig löschen",
  approval: "Alles mit Freigabe",
};

export function AutonomyLabel({ preset }: { preset: Preset }) {
  return <>{autonomyLabels[preset]}</>;
}

export function Autonomy() {
  const me = useMe();
  const t = useT();
  const client = useQueryClient();
  const current = me.autonomyPreset ?? "safe";
  const save = useMutation({
    mutationFn: (preset: Preset) => op("agent.autonomy", { preset }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["op"] }),
  });
  return (
    <div className="glass-tile grid gap-2 rounded-[18px] p-4">
      <label className="grid gap-2">
        <span className="font-semibold">
          Was dürfen deine Agents selbst tun?
        </span>
        <select
          className="well min-h-10 w-full rounded-xl px-2 text-base"
          value={current}
          disabled={save.isPending}
          onChange={(event) => {
            const preset = event.target.value;
            if (preset === "safe" || preset === "self" || preset === "approval")
              save.mutate(preset);
          }}
        >
          <option value="self">{autonomyLabels.self}</option>
          <option value="safe">{autonomyLabels.safe}</option>
          <option value="approval">{autonomyLabels.approval}</option>
        </select>
      </label>
      {current === "approval" && (
        <p className="text-meta text-text-2">
          {t("memoryUpkeep.approvalNote")}
        </p>
      )}
      {save.isError && (
        <p role="alert">Die Regel konnte nicht gespeichert werden.</p>
      )}
    </div>
  );
}
