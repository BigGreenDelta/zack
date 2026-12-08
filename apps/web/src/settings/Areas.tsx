import {
  useMutation,
  useQueryClient,
  useSuspenseQuery,
} from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import type { Area } from "@zack/core/area-definitions";
import { useId } from "react";
import { errorText, opWithEvents } from "../lib/api";
import { areasQuery } from "../shell/areas";
import { useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import { toast, undoToast } from "../ui/Toast";
import { Toggle } from "./Toggle";

export function Areas({ done }: { done?: () => void }) {
  const { data: list } = useSuspenseQuery({
    ...areasQuery,
    refetchOnMount: done ? true : "always",
  });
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
        Bereiche
      </h3>
      <p className="text-meta text-text-2">
        {owner
          ? "Gilt für alle im Workspace. Beim Ausschalten bleiben alle Daten erhalten."
          : "Ein Owner kann die Bereiche für den Workspace ändern."}
      </p>
      <div className="divide-y divide-line">
        {list.map((area) => (
          <div key={area.id}>
            <Toggle
              label={area.name}
              hint={area.description}
              detail={done ? undefined : area.hides}
              checked={area.enabled}
              disabled={!owner}
              busy={update.isPending}
              onChange={(enabled) => {
                if (!update.isPending)
                  update.mutate({ area: area.id, enabled });
              }}
            />
            {owner && !done && area.slack && (
              <SlackStatus health={area.slack} />
            )}
          </div>
        ))}
      </div>
      <FieldMessage>
        {update.error ? errorText(update.error) : null}
      </FieldMessage>
      {done && (
        <div className="flex justify-end">
          <Button variant="primary" onClick={done}>
            Fertig
          </Button>
        </div>
      )}
    </section>
  );
}

const slackDateTime = new Intl.DateTimeFormat("de-DE", {
  dateStyle: "short",
  timeStyle: "short",
});

function SlackTime({ value }: { value: string | null }) {
  return value ? (
    <time dateTime={value}>{slackDateTime.format(new Date(value))}</time>
  ) : (
    "Noch nie"
  );
}

function SlackStatus({
  health,
}: {
  health: NonNullable<OpOutput<"area.list">[number]["slack"]>;
}) {
  const { configured, workspace, lastEventAt, lastReplyAt, lastProblem } =
    health;
  return (
    <dl className="mb-3 grid gap-x-3 gap-y-1 text-meta text-text-2 grid-cols-[auto_1fr]">
      <dt>Workspace</dt>
      <dd>
        {!configured ? "Nicht verbunden" : (workspace ?? "Noch nicht erkannt")}
      </dd>
      <dt>Letztes Ereignis</dt>
      <dd>
        <SlackTime value={lastEventAt} />
      </dd>
      <dt>Letzte Antwort</dt>
      <dd>
        <SlackTime value={lastReplyAt} />
      </dd>
      <dt>Letztes Problem</dt>
      <dd>
        {lastProblem ? (
          <>
            <SlackTime value={lastProblem.at} /> · {lastProblem.message}
          </>
        ) : (
          "Keines erfasst"
        )}
      </dd>
    </dl>
  );
}
