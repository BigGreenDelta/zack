import {
  useMutation,
  useQueryClient,
  useSuspenseQuery,
} from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import type { OpOutput } from "@zack/core";
import type { Area } from "@zack/core/area-definitions";
import { useId, useState } from "react";
import { errorText, opWithEvents } from "../lib/api";
import { areasQuery, placeArea } from "../shell/areas";
import { useMe } from "../shell/data";
import { allNav } from "../shell/nav";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import { toast, undoToast } from "../ui/Toast";
import { Toggle } from "./Toggle";

/** The page an area adds, if it adds one, so switching it on shows the way in. */
const placeOf = (area: Area) =>
  allNav.find((item) => placeArea(item.to) === area);

export function Areas({
  done,
  onNavigate,
}: {
  done?: () => void;
  /** Called before following the link to a switched-on area's page. */
  onNavigate?: () => void;
}) {
  const { data: list } = useSuspenseQuery({
    ...areasQuery,
    refetchOnMount: done ? true : "always",
  });
  const me = useMe();
  const owner = me.kind === "human" && me.role === "owner";
  const title = useId();
  // Areas switched on in this sitting show the way to their page.
  const [fresh, setFresh] = useState<Area[]>([]);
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
      if (data.enabled) setFresh((current) => [...current, data.area]);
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
          : "Die Workspace-Leitung kann die Bereiche ändern."}
      </p>
      <div className="divide-y divide-line">
        {list.map((area) => {
          const place = fresh.includes(area.id) ? placeOf(area.id) : undefined;
          return (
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
                after={
                  area.enabled && place ? (
                    <p className="-mt-1 mb-2 text-meta text-text-2">
                      Steht jetzt in der Seitenleiste.{" "}
                      <Link
                        to={place.to}
                        onClick={onNavigate}
                        className="rounded-[6px] font-medium text-strom underline-offset-4 outline-none hover-fine:underline focus-visible:outline-solid"
                      >
                        {area.name} öffnen
                      </Link>
                    </p>
                  ) : undefined
                }
              />
              {owner && !done && area.slack && (
                <SlackStatus health={area.slack} />
              )}
            </div>
          );
        })}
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
