import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { useMe } from "../shell/data";
import { toast } from "../ui/Toast";
import { Toggle } from "./Toggle";

/** The workspace owner's switch: drafts and backlog tasks stay until somebody removes them. */
export function TaskExpiry() {
  const t = useT();
  const client = useQueryClient();
  const never = useMe().tasksNeverExpire === true;
  const change = useMutation({
    mutationFn: (value: boolean) => op("task.expiry", { never: value }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["op"] }),
    onError: (error) => toast.error(errorText(error)),
  });
  return (
    <Toggle
      label={t("taskExpiry.title")}
      hint={t("taskExpiry.hint")}
      checked={never}
      busy={change.isPending}
      onChange={(value) => change.mutate(value)}
    />
  );
}
