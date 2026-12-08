import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId } from "react";
import { op } from "../../lib/api";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import type { TaskDetail } from "../model";

const fields = {
  goal: "Ziel",
  done: "Erledigt",
  next: "Nächster Schritt",
  where: "Ablage",
  open: "Offen",
} as const;
const keys = Object.keys(fields) as (keyof typeof fields)[];

export function TaskStand({ task }: { task: TaskDetail }) {
  const client = useQueryClient();
  const id = useId();
  const save = useMutation({
    mutationFn: (form: FormData) =>
      op("task.stand", {
        id: task.num,
        goal: String(form.get("goal") ?? ""),
        done: String(form.get("done") ?? ""),
        next: String(form.get("next") ?? ""),
        where: String(form.get("where") ?? ""),
        open: String(form.get("open") ?? ""),
      }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["op"] }),
  });
  const stand = task.stand;
  return (
    <section className="glass-tile grid gap-2 rounded-[18px] p-3 wrap-anywhere">
      <h3 className="font-semibold">
        Stand{stand?.current && stand.takenOverAt && " · übernommen"}
      </h3>
      {stand && (
        <dl className="grid gap-1">
          {keys.map((key) => (
            <div key={key} className="flex flex-wrap gap-x-2">
              <dt className="text-meta text-text-2">{fields[key]}</dt>
              <dd>{stand[key]}</dd>
            </div>
          ))}
        </dl>
      )}
      {!!task.clarifications?.length && (
        <ul className="grid gap-1 text-meta text-text-2">
          {task.clarifications.map(({ question, answer }) => (
            <li key={question}>
              {question} · {answer}
            </li>
          ))}
        </ul>
      )}
      <details>
        <summary className="cursor-pointer text-meta text-text-2">
          {stand ? "Überarbeiten" : "Stand festhalten"}
        </summary>
        <form
          key={stand?.at}
          className="mt-2 grid gap-2"
          action={(fields) => save.mutate(fields)}
        >
          {keys.map((key) => (
            <label
              key={key}
              htmlFor={`${id}-${key}`}
              className="grid gap-1 text-meta text-text-2"
            >
              {fields[key]}
              <Input
                id={`${id}-${key}`}
                name={key}
                defaultValue={stand?.[key]}
                maxLength={300}
                required
              />
            </label>
          ))}
          <Button
            type="submit"
            className="justify-self-start"
            disabled={save.isPending}
          >
            Speichern
          </Button>
          {save.isError && (
            <p role="alert">
              Fülle alle Felder aus und kürze jedes auf höchstens 300 Zeichen.
            </p>
          )}
        </form>
      </details>
    </section>
  );
}
