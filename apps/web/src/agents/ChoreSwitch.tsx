import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { Toggle } from "../settings/Toggle";
import { useMe } from "../shell/data";
import { FieldMessage } from "../ui/Input";
import { choresQuery } from "./chores";

export function ChoreSwitch({ id }: { id: string }) {
  const t = useT();
  const me = useMe();
  const client = useQueryClient();
  const { data } = useQuery(choresQuery);
  const who = data?.agents.find((a) => a.id === id && a.personId === me.id);
  const save = useMutation({
    mutationFn: (input: { agent: string; enabled: boolean }) =>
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
      />
      <FieldMessage>{save.isError ? errorText(save.error) : null}</FieldMessage>
    </div>
  );
}
