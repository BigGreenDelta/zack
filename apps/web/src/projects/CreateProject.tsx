import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useRef, useState } from "react";
import { ApiError, errorText } from "../lib/api";
import { shellQueries, useProjects } from "../shell/data";
import { type Project, type Tier, tierLabel } from "../tasks/model";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import { IconPlus } from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import {
  archivedProjectsQuery,
  existingProject,
  useProjectActions,
} from "./data";

/**
 * What to do when the name is already a project: restore it from the
 * archive (back into its own area) or open it. Never an error sentence.
 */
function Existing({
  project,
  onDone,
}: {
  project: Project;
  onDone: () => void;
}) {
  const actions = useProjectActions();
  const navigate = useNavigate();
  return (
    <div
      role="status"
      className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-2 px-1 text-meta text-text-2"
    >
      <span className="min-w-0 flex-1">
        {project.archivedAt ? (
          <>
            „{project.name}“ liegt im Archiv. Zurückgeholt steht es wieder unter{" "}
            {tierLabel[project.tier]}.
          </>
        ) : (
          <>
            „{project.name}“ gibt es schon unter {tierLabel[project.tier]}.
          </>
        )}
      </span>
      {project.archivedAt ? (
        <Button
          size="sm"
          onClick={() => {
            onDone();
            void actions.restore(project).catch(() => {});
          }}
        >
          Wiederherstellen
        </Button>
      ) : (
        <Button
          size="sm"
          onClick={() => {
            onDone();
            void navigate({
              to: "/projekte/$slug",
              params: { slug: project.slug },
            });
          }}
        >
          Öffnen
        </Button>
      )}
    </div>
  );
}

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
  const active = useProjects().list;
  const archived = useQuery(archivedProjectsQuery);
  const client = useQueryClient();
  const [name, setName] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [existing, setExisting] = useState<Project | null>(null);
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
        className="press group flex h-11 w-full items-center gap-3 rounded-card px-3.5 text-meta text-text-3 outline-none transition-colors duration-150 hover-fine:bg-white/[0.025] hover-fine:text-text-2 focus-visible:outline-solid"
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
    setExisting(null);
    onOpenChange(false);
  };
  const submit = () => {
    const value = name.trim();
    if (!value) return close();
    setError(null);
    const place = parent?.id ?? null;
    const known = existingProject(
      value,
      [...active, ...(archived.data ?? [])],
      place,
    );
    if (known) return setExisting(known);
    setExisting(null);
    // The line stays (disabled) until the server answers, so a failure keeps
    // the name, the message and the way forward.
    setPending(true);
    actions.create({ name: value, tier, parent }).then(
      (project) => {
        setPending(false);
        close();
        onCreated(project.slug);
      },
      async (failure) => {
        setPending(false);
        // Someone else may have just created or archived it: fetch both
        // lists again and look in what came back, not in the old ones.
        if (failure instanceof ApiError && failure.code === "conflict") {
          const [fresh, gone] = await Promise.all([
            client
              .refetchQueries({ queryKey: shellQueries.projects.queryKey })
              .then(() =>
                client.getQueryData<Project[]>(shellQueries.projects.queryKey),
              ),
            archived.refetch(),
          ]);
          const found = existingProject(
            value,
            [...(fresh ?? []), ...(gone.data ?? [])],
            place,
          );
          if (found) return setExisting(found);
        }
        setError(errorText(failure));
      },
    );
  };

  return (
    <div className="py-1.5">
      <div className="flex h-11 items-center gap-3 rounded-card border border-line-strong bg-raised px-3.5 focus-within:border-strom focus-within:ring-2 focus-within:ring-strom/25">
        <span
          aria-hidden="true"
          className="size-1.5 shrink-0 rounded-full border border-text-3"
        />
        <input
          // biome-ignore lint/a11y/noAutofocus: opened on purpose to type a name
          autoFocus
          value={name}
          disabled={pending}
          aria-label={label}
          aria-invalid={error ? true : undefined}
          placeholder={parent ? "Name des Unterprojekts" : "Name des Projekts"}
          maxLength={120}
          onChange={(event) => {
            setName(event.target.value);
            setError(null);
            setExisting(null);
          }}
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
          onBlur={() => !name.trim() && !existing && !pending && close()}
          className="min-w-0 flex-1 bg-transparent text-body text-text outline-none placeholder:text-text-3"
        />
        <span className="shrink-0 text-meta text-text-3 max-sm:hidden">
          {tierLabel[tier]}
        </span>
        <Kbd keys={["Enter"]} className="pointer-coarse:hidden" />
      </div>
      {/* Pointer and touch need buttons too, not only Enter and Esc. */}
      <div className="mt-1.5 flex justify-end gap-1.5">
        <Button
          size="sm"
          variant="ghost"
          disabled={pending}
          onPointerDown={(event) => event.preventDefault()}
          onClick={close}
        >
          Abbrechen
        </Button>
        <Button
          size="sm"
          disabled={pending || !name.trim()}
          onPointerDown={(event) => event.preventDefault()}
          onClick={submit}
        >
          Anlegen
        </Button>
      </div>
      <FieldMessage>{error}</FieldMessage>
      {existing && <Existing project={existing} onDone={close} />}
    </div>
  );
}
