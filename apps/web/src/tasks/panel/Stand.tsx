import { useMutation, useQueryClient } from "@tanstack/react-query";
import { fieldLimits } from "@zack/core/text-limits";
import { useId, useRef, useState } from "react";
import { op } from "../../lib/api";
import { Button } from "../../ui/Button";
import { FieldMessage, Input } from "../../ui/Input";
import { DictateButton } from "../Dictate";
import type { TaskDetail } from "../model";

const fields = {
  goal: { label: "Ziel", hint: "Wozu das Ganze?" },
  done: { label: "Erledigt", hint: "Was ist schon fertig?" },
  next: { label: "Nächster Schritt", hint: "Was kommt als Nächstes?" },
  where: { label: "Ablage", hint: "Wo liegt es? Link oder Ordner" },
  open: { label: "Offen", hint: "Was ist noch unklar?" },
} as const;
type Key = keyof typeof fields;
const keys = Object.keys(fields) as Key[];

/** Whether the task has a handover state worth showing near the top. */
export const hasStand = (task: TaskDetail) =>
  !!task.stand || !!task.clarifications?.length;

/**
 * The handover state of a task: where it stands, in five short lines, for
 * whoever carries on (mostly written by agents). Without one it is a single
 * quiet line that says what it is; with one it reads like a card.
 */
export function TaskStand({ task }: { task: TaskDetail }) {
  const client = useQueryClient();
  const id = useId();
  const [open, setOpen] = useState(false);
  const stand = task.stand;
  const [draft, setDraft] = useState<Record<Key, string>>(
    () =>
      Object.fromEntries(keys.map((key) => [key, ""])) as Record<Key, string>,
  );
  const begin = () => {
    setDraft(
      Object.fromEntries(
        keys.map((key) => [key, stand?.[key] ?? ""]),
      ) as Record<Key, string>,
    );
    setOpen(true);
  };
  const save = useMutation({
    mutationFn: () => op("task.stand", { id: task.num, ...draft }),
    onSuccess: () => {
      setOpen(false);
      return client.invalidateQueries({ queryKey: ["op"] });
    },
  });

  const form = (
    <form
      className="grid gap-2.5"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate();
      }}
    >
      {keys.map((key) => (
        <label
          key={key}
          htmlFor={`${id}-${key}`}
          className="grid gap-1 text-meta text-text-2"
        >
          {fields[key].label}
          <StandLine
            id={`${id}-${key}`}
            value={draft[key]}
            hint={fields[key].hint}
            onChange={(value) =>
              setDraft((current) => ({
                ...current,
                [key]: value.slice(0, fieldLimits.standLine),
              }))
            }
            onCancel={() => setOpen(false)}
          />
        </label>
      ))}
      <FieldMessage>
        {save.isError
          ? `Füll alle fünf Zeilen aus, jede höchstens ${fieldLimits.standLine} Zeichen.`
          : null}
      </FieldMessage>
      <div className="flex gap-2">
        <Button
          type="submit"
          size="sm"
          variant="secondary"
          disabled={save.isPending}
          className="max-sm:h-11 pointer-coarse:h-11"
        >
          Stand speichern
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="max-sm:h-11 pointer-coarse:h-11"
          onClick={() => setOpen(false)}
        >
          Abbrechen
        </Button>
      </div>
    </form>
  );

  if (!hasStand(task))
    return open ? (
      <section className="glass-tile grid gap-2 rounded-[18px] p-3.5">
        <h3 className="font-semibold">Stand festhalten</h3>
        <p className="text-meta text-text-2">
          Wo steht das? In fünf Zeilen, für wen auch immer weitermacht.
        </p>
        {form}
      </section>
    ) : (
      <button
        type="button"
        onClick={begin}
        className="press -mx-2 flex min-h-9 items-center gap-2 rounded-control px-2 text-left text-meta text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid max-sm:min-h-11"
      >
        <span className="font-semibold text-text">Stand festhalten</span>
        <span className="truncate">· wo steht das, für wen weitermacht</span>
      </button>
    );

  return (
    <section className="glass-tile grid gap-2 rounded-[18px] p-3.5 wrap-anywhere">
      <div className="flex items-center justify-between gap-2">
        <h3 className="font-semibold">
          Stand{stand?.current && stand.takenOverAt && " · übernommen"}
        </h3>
        {!open && (
          <Button
            size="sm"
            variant="ghost"
            className="-my-1 max-sm:h-11 pointer-coarse:h-11"
            onClick={begin}
          >
            Überarbeiten
          </Button>
        )}
      </div>
      {open ? (
        form
      ) : (
        <>
          {stand && (
            <dl className="grid gap-1">
              {keys.map((key) => (
                <div key={key} className="flex flex-wrap gap-x-2">
                  <dt className="text-meta text-text-2">{fields[key].label}</dt>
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
        </>
      )}
    </section>
  );
}

/** One line of the Stand, with the microphone at its end. */
function StandLine({
  id,
  value,
  hint,
  onChange,
  onCancel,
}: {
  id: string;
  value: string;
  hint: string;
  onChange: (value: string) => void;
  onCancel: () => void;
}) {
  const field = useRef<HTMLInputElement>(null);
  return (
    <span className="relative">
      <Input
        ref={field}
        id={id}
        value={value}
        placeholder={hint}
        maxLength={fieldLimits.standLine}
        required
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            onCancel();
          }
        }}
        className="pr-12 max-sm:pr-14"
      />
      <span className="absolute top-1/2 right-1 -translate-y-1/2">
        <DictateButton field={field} onText={onChange} />
      </span>
    </span>
  );
}
