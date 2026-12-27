import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { useT } from "../i18n";
import { op, opKey } from "../lib/api";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";

export function AgentDraftLimit({
  agent,
  limit,
}: {
  agent: string;
  limit?: number;
}) {
  const t = useT();
  const client = useQueryClient();
  const id = useId();
  const [value, setValue] = useState(String(limit ?? ""));
  const save = useMutation({
    mutationFn: () =>
      op("agent.profile", { agent, draftLimit: value ? Number(value) : null }),
    onSuccess: () =>
      client.invalidateQueries({ queryKey: opKey("actor.list") }),
  });
  return (
    <form
      className="grid gap-1 px-2 py-2"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate();
      }}
    >
      <div className="flex flex-wrap items-center gap-2">
        <label htmlFor={id} className="mr-auto text-meta text-text-2">
          {t("webAgents.openDrafts")}
        </label>
        <div className="w-32">
          <Input
            id={id}
            type="number"
            min={1}
            max={1000}
            placeholder={t("webAgents.noLimit")}
            aria-describedby={`${id}-help`}
            disabled={save.isPending}
            value={value}
            onChange={(event) => setValue(event.target.value)}
          />
        </div>
        {value !== String(limit ?? "") && (
          <Button type="submit" disabled={save.isPending}>
            {t("webAgents.save")}
          </Button>
        )}
      </div>
      <p id={`${id}-help`} className="text-meta text-text-3">
        {t("webAgents.draftLimitHelp")}
      </p>
      {save.isError && <p role="alert">{t("webAgents.checkProfile")}</p>}
    </form>
  );
}
