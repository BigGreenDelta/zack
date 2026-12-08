import { useState } from "react";
import { errorText } from "../lib/api";
import { isoDate } from "../tasks/model";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { FieldMessage } from "../ui/Input";
import { Tooltip } from "../ui/Tooltip";
import {
  defaultLevel,
  type Kind,
  KindIcon,
  kindLabel,
  kinds,
  type Level,
  levelName,
} from "./kinds";

export type NewEntry = { title: string; kind: Kind; level: Level; at: string };

const field =
  "well h-9 rounded-full px-3.5 text-meta font-medium text-text outline-none focus-visible:outline-solid pointer-coarse:h-11";

/**
 * Inline form for a timeline entry: title first, then kind, date and level.
 * Enter adds, Esc closes. The level follows the kind until changed by hand.
 */
export function AddEntry({
  onAdd,
  onClose,
}: {
  onAdd: (entry: NewEntry) => Promise<unknown>;
  onClose: () => void;
}) {
  const today = isoDate(new Date());
  const [title, setTitle] = useState("");
  const [kind, setKind] = useState<Kind>("note");
  const [level, setLevel] = useState<Level | null>(null);
  const [date, setDate] = useState(today);
  const [error, setError] = useState<string | null>(null);

  const submit = () => {
    const text = title.trim();
    if (!text) return;
    const at =
      date === today
        ? new Date().toISOString()
        : new Date(`${date}T12:00:00`).toISOString();
    setError(null);
    setTitle("");
    onAdd({ title: text, kind, level: level ?? defaultLevel[kind], at }).catch(
      (failure) => {
        setTitle(text);
        setError(errorText(failure));
      },
    );
  };
  const keys = (event: React.KeyboardEvent) => {
    if (event.key === "Enter" && !event.nativeEvent.isComposing) {
      event.preventDefault();
      submit();
    }
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: Enter/Esc from any field of the form
    <div onKeyDown={keys} className="glass-tile mb-6 rounded-[18px] p-3">
      <input
        // biome-ignore lint/a11y/noAutofocus: opened on purpose to type a title
        autoFocus
        value={title}
        aria-label="Titel des Eintrags"
        aria-invalid={error ? true : undefined}
        placeholder="Was ist passiert?"
        maxLength={120}
        onChange={(event) => {
          setTitle(event.target.value);
          setError(null);
        }}
        className="h-10 w-full bg-transparent px-1.5 text-title font-medium text-text outline-none placeholder:font-normal placeholder:text-text-3"
      />
      <FieldMessage>{error}</FieldMessage>
      <div className="mt-2 flex flex-wrap items-center gap-2">
        <fieldset className="flex items-center gap-0.5">
          <legend className="sr-only">Art</legend>
          {kinds.map((value) => (
            <Tooltip key={value} content={kindLabel[value]}>
              <button
                type="button"
                aria-label={kindLabel[value]}
                aria-pressed={kind === value}
                onClick={() => setKind(value)}
                className={cx(
                  "press flex size-8 items-center justify-center rounded-full outline-none transition-colors duration-150 focus-visible:outline-solid pointer-coarse:size-10",
                  kind === value
                    ? "bg-[rgb(111_157_255/0.22)] text-text shadow-[inset_0_0_0_1px_rgb(111_157_255/0.55)]"
                    : "text-text-3 hover-fine:bg-fill-2 hover-fine:text-text-2",
                )}
              >
                <KindIcon kind={value} />
              </button>
            </Tooltip>
          ))}
        </fieldset>
        <input
          type="date"
          value={date}
          max={today}
          aria-label="Datum"
          onChange={(event) => setDate(event.target.value || today)}
          className={cx(field, "tabular [color-scheme:dark]")}
        />
        <select
          value={level ?? defaultLevel[kind]}
          aria-label="Ebene"
          onChange={(event) => setLevel(Number(event.target.value) as Level)}
          className={cx(field, "select-field")}
        >
          {([1, 2, 3] as const).map((value) => (
            <option key={value} value={value}>
              {levelName[value]}
            </option>
          ))}
        </select>
        <div className="ml-auto flex items-center gap-2">
          <Button variant="ghost" size="sm" onClick={onClose}>
            Abbrechen
          </Button>
          <Button size="sm" disabled={!title.trim()} onClick={submit}>
            Eintragen
          </Button>
        </div>
      </div>
    </div>
  );
}
