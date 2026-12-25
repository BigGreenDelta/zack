import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import { IconChevron } from "../ui/icons";
import { toast } from "../ui/Toast";
import { agentProjectsQuery, type Choice } from "./agent-model";
import { ProjectChoice } from "./ProjectChoice";

/** One line on an agent's card: its projects, and the choice behind it. */
export function AgentProjects({ agent }: { agent: string }) {
  const t = useT();
  const queries = useQueryClient();
  const { data } = useQuery(agentProjectsQuery(agent));
  /** Undefined until the person changes something. */
  const [draft, setDraft] = useState<Choice>();
  const save = useMutation({
    mutationFn: (projects: Choice) => op("access.limit", { agent, projects }),
    onSuccess: async () => {
      await queries.invalidateQueries({ queryKey: ["op"] });
      setDraft(undefined);
      toast.success(t("webAgents.saved"));
    },
  });
  if (!data?.enforced) return null;
  const names = data.chosen?.map(
    ({ project }) =>
      data.projects.find(({ slug }) => slug === project)?.name ?? project,
  );
  const what = !names
    ? data.person
      ? t("groups.agentSameAs", { person: data.person })
      : t("groups.agentSameAsYou")
    : names.length
      ? names.join(", ")
      : t("groups.agentNoProjects");
  return (
    <details className="group px-2 py-2 text-meta text-text-2">
      <summary className="flex cursor-pointer list-none items-center gap-2 [&::-webkit-details-marker]:hidden">
        <IconChevron
          size={12}
          aria-hidden="true"
          className="shrink-0 transition-transform duration-150 ease-[var(--ease-out)] group-open:rotate-90"
        />
        <span className="min-w-0 truncate">
          {t("groups.agentLine", { projects: what })}
        </span>
      </summary>
      <form
        className="mt-3 flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (draft !== undefined) save.mutate(draft);
        }}
      >
        {data.person && (
          <p>{t("groups.agentOthers", { person: data.person })}</p>
        )}
        <ProjectChoice
          data={data}
          value={draft === undefined ? data.chosen : draft}
          onChange={(next) => {
            save.reset();
            setDraft(next);
          }}
        />
        <FieldMessage>{save.error ? errorText(save.error) : null}</FieldMessage>
        <Button
          type="submit"
          className="self-start"
          disabled={draft === undefined || save.isPending}
        >
          {t("webAgents.save")}
        </Button>
      </form>
    </details>
  );
}
