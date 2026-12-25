import type { UseQueryResult } from "@tanstack/react-query";
import { useT } from "../i18n";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import type { AgentProjects, Choice } from "./agent-model";
import { ProjectChoice } from "./ProjectChoice";

type Query = Pick<
  UseQueryResult<AgentProjects>,
  "data" | "isError" | "isFetching" | "refetch"
>;

/**
 * Whether an agent may be connected: only once its projects are known. Without
 * them it would get everything its person sees, and nobody was asked.
 */
export const projectsKnown = (query: Pick<Query, "data">) => !!query.data;

/** "Which projects?" on the connect screen, also while it is not known yet. */
export function ConnectProjects({
  query,
  value,
  onChange,
}: {
  query: Query;
  /** Undefined until the person chooses: then nothing changes. */
  value: Choice | undefined;
  onChange: (next: Choice) => void;
}) {
  const t = useT();
  const { data } = query;
  // Switched off on this server: there is nothing to choose.
  if (data && !data.enforced) return null;
  return (
    <fieldset className="mt-5 min-w-0">
      <legend className="mb-2 text-meta font-semibold text-text">
        {t("groups.agentWhich")}
      </legend>
      {data ? (
        <ProjectChoice
          data={data}
          value={value === undefined ? data.chosen : value}
          onChange={onChange}
        />
      ) : query.isError ? (
        <>
          <FieldMessage>{t("groups.agentLoadFailed")}</FieldMessage>
          <Button
            className="mt-2"
            disabled={query.isFetching}
            onClick={() => void query.refetch()}
          >
            {t("capture.tryAgain")}
          </Button>
        </>
      ) : (
        <p role="status" className="text-meta text-text-2">
          {t("groups.agentLoading")}
        </p>
      )}
    </fieldset>
  );
}
