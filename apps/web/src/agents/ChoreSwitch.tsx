import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpInput } from "@zack/core";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { Toggle } from "../settings/Toggle";
import { useMe } from "../shell/data";
import { FieldMessage, field } from "../ui/Input";
import { choresQuery } from "./chores";

export function ChoreSwitch({ id }: { id: string }) {
  const t = useT();
  const me = useMe();
  const client = useQueryClient();
  const { data } = useQuery(choresQuery);
  const who = data?.agents.find((a) => a.id === id && a.personId === me.id);
  const save = useMutation({
    mutationFn: (input: OpInput<"ai.chore_switch">) =>
      op("ai.chore_switch", input),
    onSettled: () =>
      client.invalidateQueries({ queryKey: choresQuery.queryKey }),
  });
  if (!who) return null;
  return (
    <div className="px-2">
      <Toggle
        label={t("webAgents.choreSwitch")}
        hint={t("webAgents.choreHelp")}
        detail={
          who.online
            ? undefined
            : t(
                Date.parse(who.pauseUntil ?? "") > Date.now()
                  ? "webAgents.chorePaused"
                  : "webAgents.choreOffline",
              )
        }
        checked={who.enabled}
        busy={save.isPending}
        onChange={(enabled) => save.mutate({ agent: who.agent, enabled })}
        after={
          who.enabled && (
            <label className="flex items-center gap-4 text-body text-text">
              <span className="min-w-0 flex-1">
                {t("webAgents.choreAtOnce")}
              </span>
              <span className="w-20 shrink-0">
                <select
                  className={`${field} select-field h-11 pr-9`}
                  value={who.atOnce}
                  disabled={save.isPending}
                  onChange={(event) =>
                    save.mutate({
                      agent: who.agent,
                      enabled: true,
                      atOnce: Number(event.target.value),
                    })
                  }
                >
                  {[1, 2, 3, 4, 5, 6, 7, 8].map((count) => (
                    <option key={count}>{count}</option>
                  ))}
                </select>
              </span>
            </label>
          )
        }
      />
      <FieldMessage>{save.isError ? errorText(save.error) : null}</FieldMessage>
    </div>
  );
}
