import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { choreReason } from "../agents/ChoreActivity";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import type { HistoryEvent } from "./describe";

/** How a chore ended: why not, how many tries, and the pages it was about. */
export function ChoreResult({
  chore,
}: {
  chore: NonNullable<HistoryEvent["chore"]>;
}) {
  const t = useT();
  const client = useQueryClient();
  const again = useMutation({
    mutationFn: (id: string) => op("ai.chore_retry", { id }),
    onSettled: () => client.invalidateQueries({ queryKey: ["op"] }),
  });
  const { failed, reason, tries, pages, retryId } = chore;
  return (
    <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-meta text-text-2 [overflow-wrap:anywhere]">
      <span>
        {failed && (
          <span className="text-glut">
            {t(reason ? choreReason[reason] : "webAgents.choreFailed")}
          </span>
        )}
        {failed && " · "}
        {tries === 1
          ? t("webAgents.choreOneTry")
          : t("webAgents.choreTries", { count: tries })}
      </span>
      {pages.map(({ slug, title }) => (
        <Link
          key={slug}
          to="/wiki/$slug"
          params={{ slug }}
          className="touch-hit underline decoration-line-strong underline-offset-[3px] hover-fine:text-text"
        >
          {title}
        </Link>
      ))}
      {retryId && (
        <Button
          variant="secondary"
          size="sm"
          disabled={again.isPending}
          onClick={() => again.mutate(retryId)}
        >
          {t("webInbox.tryAgain")}
        </Button>
      )}
      {again.data?.queued === false && (
        <span>{t("webAgents.choreChanged")}</span>
      )}
      {again.isError && <FieldMessage>{errorText(again.error)}</FieldMessage>}
    </div>
  );
}
