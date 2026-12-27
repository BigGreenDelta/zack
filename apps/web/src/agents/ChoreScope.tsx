import { useId, useState } from "react";
import { useT } from "../i18n";
import { useProjects } from "../shell/data";
import { Button } from "../ui/Button";
import type { Candidate, Choice } from "./chores";

export function ChoreScope({
  agent,
  rows,
  busy,
  adding,
  request,
  onSave,
  onCancel,
}: {
  agent: string;
  rows: Choice[];
  busy: boolean;
  adding?: Candidate;
  request?: boolean;
  onSave: (projects: string[] | null) => void;
  onCancel: () => void;
}) {
  const t = useT();
  const id = useId();
  const projects = useProjects();
  const [all, setAll] = useState(
    !rows.length || rows.some((p) => p.project === null),
  );
  const [selected, setSelected] = useState(
    rows.flatMap((p) => (p.project ? [p.project] : [])),
  );
  const choices = new Map(projects.list.map((p) => [p.slug, p.name]));
  for (const slug of selected) if (!choices.has(slug)) choices.set(slug, slug);
  return (
    <fieldset
      disabled={busy}
      className="min-w-0 rounded-card bg-fill-1 p-3 text-meta text-text"
    >
      <legend className="sr-only">
        {t("webAgents.choreScope", { agent })}
      </legend>
      <p className="text-text-2">{t("webAgents.choreScopeHelp")}</p>
      {adding && !adding.enabled && (
        <p className="mt-1">
          {request
            ? t("webAgents.choreRequestHelp", { agent, person: adding.person })
            : t("webAgents.choreSaveHelp", { agent })}
        </p>
      )}
      {[true, false].map((value) => (
        <label
          key={String(value)}
          className="flex min-h-10 items-center gap-2.5"
        >
          <input
            type="radio"
            name={id}
            checked={all === value}
            onChange={() => setAll(value)}
            className="size-4 shrink-0 accent-[var(--color-strom)]"
          />
          {t(value ? "webAgents.choreEverything" : "webAgents.choreProjects")}
        </label>
      ))}
      {!all && (
        <div className="well max-h-56 overflow-y-auto rounded-control px-3">
          {Array.from(choices, ([slug, name]) => (
            <label key={slug} className="flex min-h-11 items-center gap-2.5">
              <input
                type="checkbox"
                className="size-4 shrink-0 accent-[var(--color-strom)]"
                checked={selected.includes(slug)}
                onChange={(e) =>
                  setSelected(
                    e.target.checked
                      ? [...selected, slug]
                      : selected.filter((s) => s !== slug),
                  )
                }
              />
              <span className="min-w-0 [overflow-wrap:anywhere]">{name}</span>
            </label>
          ))}
        </div>
      )}
      <div className="mt-2 flex flex-wrap justify-end gap-2">
        <Button size="sm" variant="ghost" onClick={onCancel}>
          {t("webAgents.cancel")}
        </Button>
        <Button
          size="sm"
          disabled={!all && !selected.length}
          onClick={() => onSave(all ? null : selected)}
        >
          {t(request ? "webAgents.choreRequest" : "webAgents.save")}
        </Button>
      </div>
    </fieldset>
  );
}
