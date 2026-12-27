import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useT } from "../i18n";
import { errorText, op, opQuery } from "../lib/api";
import { Button } from "../ui/Button";
import { toast } from "../ui/Toast";

const preview = opQuery("actor.mentions_preview", {});

/** All visible cards share one scan, including after a partial replacement. */
export function OldHandles({ id, agent }: { id: string; agent?: boolean }) {
  const t = useT();
  const client = useQueryClient();
  const row = useQuery(preview).data?.find((item) => item.id === id);
  const replace = useMutation({
    mutationFn: (handle: string) =>
      op("actor.mentions", { replace: { id, handle } }),
    onSuccess: async ([result]) => {
      if (!result?.handles.length) toast(t("webAgents.mentionsDone"));
      await client.invalidateQueries({ queryKey: ["op"] });
    },
    onError: (error) => toast.error(errorText(error)),
  });
  if (!row?.handles.length) return null;
  const left =
    row.denied + row.others + row.typing + row.uncertain + row.tooLong;
  const reasons = [
    left ? t("webAgents.mentionsLeft", { count: left }) : "",
    row.others ? t("webAgents.mentionsOthers", { count: row.others }) : "",
    row.others && agent ? t("webAgents.mentionsOwner") : "",
    row.denied ? t("webAgents.mentionsDenied", { count: row.denied }) : "",
    row.typing ? t("webAgents.mentionsTyping", { count: row.typing }) : "",
    row.uncertain
      ? t("webAgents.mentionsUncertain", { count: row.uncertain })
      : "",
    row.tooLong ? t("webAgents.mentionsLong", { count: row.tooLong }) : "",
  ].filter(Boolean);
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 rounded-[12px] bg-fill-1 px-3 py-2">
      <div
        className="min-w-0 flex-1 basis-56 text-meta text-text-2 [overflow-wrap:anywhere]"
        aria-live="polite"
      >
        <span className="font-medium text-text">
          {t("webAgents.oldHandles", {
            names: row.handles.map((handle) => `@${handle}`).join(", "),
          })}
        </span>{" "}
        {t("webAgents.mentionCount", {
          count: row.mentions,
          places: row.places,
        })}
        {!!reasons.length && <p className="mt-1">{reasons.join(" ")}</p>}
      </div>
      <Button
        variant="secondary"
        size="sm"
        disabled={replace.isPending}
        onClick={() => replace.mutate(row.handle)}
      >
        {t("webAgents.replaceDrop")}
      </Button>
    </div>
  );
}
