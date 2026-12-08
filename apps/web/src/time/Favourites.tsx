import { useQuery } from "@tanstack/react-query";
import { errorText, opQuery } from "../lib/api";
import type { TaskDetail } from "../tasks/model";
import { Button } from "../ui/Button";
import { toast } from "../ui/Toast";
import { useTimeWrite } from "./actions";

export function PinTaskButton({ task }: { task: TaskDetail }) {
  const query = useQuery(opQuery("time.favourites", { limit: 1 }));
  const { write, busy } = useTimeWrite();
  if (!task.project || task.status === "draft" || task.status === "trash")
    return null;
  const existing = query.data?.favourites.find(
    (fav) => fav.task?.num === task.num && !fav.description,
  );
  return (
    <Button
      size="sm"
      variant="ghost"
      disabled={busy}
      onClick={() => {
        if (existing) {
          void write(
            "time.favourite_delete",
            { id: existing.id },
            "Favorit gelöst",
          ).catch((err) => toast.error(errorText(err)));
        } else {
          void write(
            "time.favourite_save",
            { task: task.num, label: task.title.slice(0, 60) },
            "Aufgabe als Timer-Favorit angeheftet",
          ).catch((err) => toast.error(errorText(err)));
        }
      }}
    >
      {existing ? "Angeheftet" : "Anheften"}
    </Button>
  );
}
