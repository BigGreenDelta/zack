import { useMutation, useQueryClient } from "@tanstack/react-query";
import type { Area } from "@zack/core/area-definitions";
import { useId } from "react";
import { errorText, opWithEvents } from "../lib/api";
import { areasQuery, useAreas } from "../shell/areas";
import { useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import { toast, undoToast } from "../ui/Toast";
import { Toggle } from "./Toggle";

export function Areas({ done }: { done?: () => void }) {
  const list = useAreas();
  const me = useMe();
  const owner = me.kind === "human" && me.role === "owner";
  const title = useId();
  const client = useQueryClient();
  const update = useMutation({
    mutationFn: ({ area, enabled }: { area: Area; enabled: boolean }) =>
      opWithEvents("area.set", { area, enabled }),
    onSuccess: ({ data, events }) => {
      client.setQueryData(areasQuery.queryKey, (items) =>
        items?.map((item) =>
          item.id === data.area ? { ...item, enabled: data.enabled } : item,
        ),
      );
      void client.invalidateQueries({ queryKey: ["op"] });
      const area = list.find((item) => item.id === data.area);
      const event = events[0];
      if (event && area)
        undoToast(
          `${area.name} ${data.enabled ? "eingeschaltet" : "ausgeschaltet"}`,
          () => {
            void opWithEvents("history.revert", { id: event })
              .then(() => client.invalidateQueries({ queryKey: ["op"] }))
              .catch((error) => toast.error(errorText(error)));
          },
        );
    },
  });
  return (
    <section aria-labelledby={title} className="flex flex-col gap-1">
      <h3 id={title} className="pb-1 text-eyebrow font-semibold text-text-3">
        {done ? "Was braucht ihr?" : "Bereiche"}
      </h3>
      <p className="text-meta text-text-2">
        {owner
          ? "Gilt für alle im Workspace. Beim Ausschalten bleiben alle Daten erhalten."
          : "Ein Owner kann die Bereiche für den Workspace ändern."}
      </p>
      <div className="divide-y divide-line">
        {list.map((area) => (
          <Toggle
            key={area.id}
            label={area.name}
            hint={area.description}
            detail={area.hides}
            checked={area.enabled}
            disabled={!owner}
            busy={update.isPending}
            onChange={(enabled) => {
              if (!update.isPending) update.mutate({ area: area.id, enabled });
            }}
          />
        ))}
      </div>
      <FieldMessage>
        {update.error ? errorText(update.error) : null}
      </FieldMessage>
      {done && (
        <div className="flex justify-end">
          <Button variant="ghost" onClick={done}>
            Überspringen
          </Button>
          <Button variant="primary" onClick={done}>
            Fertig
          </Button>
        </div>
      )}
    </section>
  );
}
