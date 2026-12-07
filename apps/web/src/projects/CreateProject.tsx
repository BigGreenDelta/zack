import { useRef, useState } from "react";
import { errorText } from "../lib/api";
import { type Project, type Tier, tierLabel } from "../tasks/model";
import { FieldMessage } from "../ui/Input";
import { IconPlus } from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import { useProjectActions } from "./data";

/**
 * Creates a project inline: name first, the tier comes from the section and
 * the parent from the row it was opened under. Enter creates, Esc closes.
 */
export function CreateProject({
  tier,
  parent,
  open,
  onOpenChange,
  onCreated,
}: {
  tier: Tier;
  parent?: Project;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCreated: (slug: string) => void;
}) {
  const actions = useProjectActions();
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const label = parent
    ? `Unterprojekt von ${parent.name}`
    : `Projekt in ${tierLabel[tier]}`;

  if (!open)
    return parent ? null : (
      <button
        ref={opener}
        type="button"
        onClick={() => onOpenChange(true)}
        className="press group flex h-11 w-full items-center gap-3 rounded-card px-3.5 text-meta text-text-3 outline-none transition-colors duration-150 hover-fine:bg-white/[0.025] hover-fine:text-text-2 focus-visible:ring-2 focus-visible:ring-chrome/50"
      >
        <span className="flex size-1.5 items-center justify-center">
          <IconPlus size={14} className="shrink-0" />
        </span>
        <span className="flex-1 text-left">{label}</span>
        <Kbd
          shortcut="project.new"
          className="opacity-0 transition-opacity duration-150 group-hover:opacity-100"
        />
      </button>
    );

  const close = () => {
    setName("");
    setError(null);
    onOpenChange(false);
  };
  const submit = () => {
    const value = name.trim();
    if (!value) return close();
    setError(null);
    const created = actions.create({ name: value, tier, parent });
    created.then(
      (project) => onCreated(project.slug),
      (failure) => {
        setName(value);
        setError(errorText(failure));
        onOpenChange(true);
      },
    );
    setName("");
    onOpenChange(false);
  };

  return (
    <div className="py-1.5">
      <div className="flex h-11 items-center gap-3 rounded-card border border-line-strong bg-raised px-3.5 focus-within:border-white/25 focus-within:ring-2 focus-within:ring-chrome/15">
        <span
          aria-hidden="true"
          className="size-1.5 shrink-0 rounded-full border border-text-3"
        />
        <input
          // biome-ignore lint/a11y/noAutofocus: opened on purpose to type a name
          autoFocus
          value={name}
          aria-label={label}
          aria-invalid={error ? true : undefined}
          placeholder={parent ? "Name des Unterprojekts" : "Name des Projekts"}
          maxLength={120}
          onChange={(event) => setName(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              submit();
            }
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              close();
              // Back to the button that opened it, once the input is gone.
              requestAnimationFrame(() => opener.current?.focus());
            }
          }}
          onBlur={() => !name.trim() && close()}
          className="min-w-0 flex-1 bg-transparent text-body text-text outline-none placeholder:text-text-3"
        />
        <span className="shrink-0 text-meta text-text-3 max-sm:hidden">
          {tierLabel[tier]}
        </span>
        <Kbd keys={["Enter"]} />
      </div>
      <FieldMessage>{error}</FieldMessage>
    </div>
  );
}
