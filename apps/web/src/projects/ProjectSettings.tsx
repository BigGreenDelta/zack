import { useNavigate } from "@tanstack/react-router";
import { fieldLimits } from "@zack/core/text-limits";
import { useId, useState } from "react";
import { errorText } from "../lib/api";
import { useProjects } from "../shell/data";
import { tierHint } from "../shell/terms";
import { type Project, type Tier, tierLabel, tiers } from "../tasks/model";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { projectColors } from "../ui/hue";
import { FieldMessage, Input } from "../ui/Input";
import { IconArchive, IconCheck } from "../ui/icons";
import { useProjectActions } from "./data";

const colorNames: Record<string, string> = {
  "#a78bfa": "Violett",
  "#5fd4f5": "Cyan",
  "#ff8fb1": "Rosa",
  "#c8e870": "Limette",
  "#8fa8ff": "Taubenblau",
  "#62e6b4": "Minze",
  "#f0d9a8": "Sand",
  "#e58cf0": "Orchidee",
  "#dfe6f5": "Silber",
};

/**
 * Everything about a project in one place: name, area (with what each area
 * means), colour, and archiving. Opened from the project page and the row
 * menu on Projekte.
 */
export function ProjectSettings({
  project,
  open,
  onOpenChange,
}: {
  project: Project;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={`${project.name} bearbeiten`}
      className="w-[min(560px,calc(100vw-32px))]"
    >
      {open && (
        <SettingsForm
          key={project.id}
          project={project}
          onDone={() => onOpenChange(false)}
        />
      )}
    </Dialog>
  );
}

function SettingsForm({
  project,
  onDone,
}: {
  project: Project;
  onDone: () => void;
}) {
  const actions = useProjectActions();
  const navigate = useNavigate();
  const { hue, list } = useProjects();
  // Only what was changed here; everything else reads through to the project.
  const [edits, setEdits] = useState<
    Partial<Pick<Project, "name" | "tier" | "color">>
  >({});
  const name = edits.name ?? project.name;
  const tier = edits.tier ?? project.tier;
  const color = edits.color !== undefined ? edits.color : project.color;
  const setName = (value: string) => setEdits((e) => ({ ...e, name: value }));
  const setTier = (value: Tier) => setEdits((e) => ({ ...e, tier: value }));
  const setColor = (value: string | null) =>
    setEdits((e) => ({ ...e, color: value }));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const nameId = useId();
  const shown = color ?? hue(project.slug) ?? null;
  const taken = new Set(
    list
      .filter((p) => p.id !== project.id && !p.parentId)
      .map((p) => (p.color ?? hue(p.slug))?.toLowerCase()),
  );
  const child = !!project.parentId;

  const save = async () => {
    const trimmed = name.trim();
    if (!trimmed) return setError("Ein Projekt braucht einen Namen.");
    setBusy(true);
    setError(null);
    try {
      await actions.update(project, {
        name: trimmed,
        tier,
        color,
        ...(tier !== "produkt" && project.focus ? { focus: null } : {}),
      });
      onDone();
    } catch (failure) {
      setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      className="flex flex-col gap-5 px-6 pt-4 pb-6"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <div className="flex flex-col gap-1.5">
        <label htmlFor={nameId} className="text-meta font-medium text-text-2">
          Name
        </label>
        <Input
          id={nameId}
          value={name}
          maxLength={fieldLimits.projectName}
          aria-invalid={error ? true : undefined}
          onChange={(event) => {
            setName(event.target.value);
            setError(null);
          }}
        />
        <FieldMessage>{error}</FieldMessage>
      </div>

      <fieldset className="flex flex-col gap-1.5" disabled={child}>
        <legend className="mb-1.5 text-meta font-medium text-text-2">
          Bereich
          {child && (
            <span className="font-normal text-text-3">
              {" "}
              · wie das übergeordnete Projekt
            </span>
          )}
        </legend>
        {tiers.map((value) => (
          <label
            key={value}
            className={cx(
              "flex cursor-pointer items-start gap-3 rounded-[14px] px-3.5 py-2.5 transition-[background-color] duration-150 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-strom has-[:disabled]:cursor-default has-[:disabled]:opacity-60",
              tier === value ? "glass-lit" : "hover-fine:bg-fill-1",
            )}
          >
            <input
              type="radio"
              name="tier"
              value={value}
              checked={tier === value}
              onChange={() => setTier(value)}
              className="sr-only"
            />
            <span
              aria-hidden="true"
              className={cx(
                "mt-[3px] grid size-4 shrink-0 place-items-center rounded-full border",
                tier === value
                  ? "border-strom bg-strom text-ink"
                  : "border-line-strong",
              )}
            >
              {tier === value && <IconCheck size={10} strokeWidth={2.2} />}
            </span>
            <span className="min-w-0">
              <span className="block text-body font-medium text-text">
                {tierLabel[value]}
              </span>
              <span className="block text-meta text-text-2">
                {tierHint[value]}
              </span>
            </span>
          </label>
        ))}
      </fieldset>

      <fieldset>
        <legend className="mb-2 text-meta font-medium text-text-2">
          Farbe
          {child && !project.color && (
            <span className="font-normal text-text-3">
              {" "}
              · jetzt ein Ton des übergeordneten Projekts
            </span>
          )}
        </legend>
        <div className="flex flex-wrap gap-1.5">
          {projectColors.map((value) => {
            const on = shown?.toLowerCase() === value;
            return (
              <label
                key={value}
                title={`${colorNames[value] ?? value}${
                  !on && taken.has(value) ? " · schon vergeben" : ""
                }`}
                className={cx(
                  "relative grid size-11 cursor-pointer place-items-center rounded-full transition-[background-color] duration-150 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-strom",
                  on ? "glass-lit" : "hover-fine:bg-fill-2",
                )}
              >
                <input
                  type="radio"
                  name="color"
                  value={value}
                  checked={on}
                  onChange={() => setColor(value)}
                  className="sr-only"
                  aria-label={colorNames[value] ?? value}
                />
                <Bead hue={value} size={14} />
                {!on && taken.has(value) && (
                  <span
                    aria-hidden="true"
                    className="absolute right-2 bottom-2 size-1.5 rounded-full bg-text-3"
                  />
                )}
              </label>
            );
          })}
        </div>
        <p className="mt-1.5 text-meta text-text-3">
          Ein Punkt heißt: Diese Farbe trägt schon ein anderes Projekt.
        </p>
      </fieldset>

      <div className="flex flex-wrap items-center gap-2 pt-1 max-sm:flex-row max-sm:justify-end">
        <Button
          variant="ghost"
          icon={<IconArchive size={14} />}
          className="max-sm:order-last max-sm:mr-auto max-sm:-ml-3"
          onClick={() => {
            onDone();
            void actions.archive(project);
            void navigate({ to: "/projekte" });
          }}
        >
          Archivieren
        </Button>
        <span className="flex-1 max-sm:hidden" />
        <Button variant="ghost" onClick={onDone} className="max-sm:ml-auto">
          Abbrechen
        </Button>
        <Button type="submit" variant="primary" disabled={busy}>
          Speichern
        </Button>
      </div>
    </form>
  );
}
