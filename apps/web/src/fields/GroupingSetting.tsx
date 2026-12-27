import { taskFieldLimits } from "@zack/core/task-field-limits";
import { useId, useState } from "react";
import { useT } from "../i18n";
import { useProjects } from "../shell/data";
import { useTaskActions } from "../tasks/actions";
import type { Project } from "../tasks/model";
import { FieldMessage, Input } from "../ui/Input";
import { groupingChoices } from "./choices";
import { useTaskFields } from "./data";
import { selectStyle } from "./FieldControl";

/** Project settings may stay open while a field is changed in the nested dialog. */
export function useGrouping(project: Project) {
  const { run } = useTaskActions();
  const t = useT();
  const id = useProjects().byId.get(project.id)?.grouping?.fieldId;
  return {
    id,
    set: (
      field: string | null | { name: string; choices: string[] },
      inline = false,
    ) =>
      run({
        name: "field.group",
        input: { project: project.slug, field },
        undoLabel: t("fields.groupChanged"),
        inline,
      }),
  };
}

export function useGroupingSetting(project: Project) {
  const t = useT();
  const group = useGrouping(project);
  const id = useId();
  const fields = useTaskFields([project.slug]);
  const options = fields?.filter((field) => field.kind === "choice") ?? [];
  const [selected, select] = useState<string>();
  const value = selected ?? group.id ?? "";
  const [name, setName] = useState(t("fields.epic"));
  const [line, setLine] = useState("");
  const [checked, setChecked] = useState(false);
  const { choices, problem } = groupingChoices(line);
  const create = value === "new";
  return {
    validate: () => {
      setChecked(create);
      return !create || (!!name.trim() && !problem);
    },
    save: async () => {
      if (selected === undefined || value === (group.id ?? "")) return;
      await group.set(
        create ? { name: name.trim(), choices } : value || null,
        true,
      );
      select(undefined);
    },
    control: (
      <div className="flex flex-col gap-3 text-meta font-medium text-text-2">
        <label className="flex flex-col gap-1.5">
          {t("fields.groupBy")}
          <select
            className={selectStyle}
            value={value}
            disabled={!fields}
            onChange={(event) => {
              setChecked(false);
              select(event.target.value);
            }}
          >
            <option value="">{t("fields.groupNothing")}</option>
            {options.map((field) => (
              <option key={field.id} value={field.id}>
                {field.name}
              </option>
            ))}
            {fields && fields.length < taskFieldLimits.fields && (
              <option value="new">{t("fields.groupNew")}</option>
            )}
          </select>
        </label>
        {create && (
          <>
            <label htmlFor={`${id}-name`} className="flex flex-col gap-1.5">
              {t("fields.name")}
              <Input
                aria-invalid={(checked && !name.trim()) || undefined}
                aria-describedby={`${id}-name-error`}
                id={`${id}-name`}
                value={name}
                maxLength={taskFieldLimits.name}
                onChange={(event) => setName(event.target.value)}
              />
              <FieldMessage id={`${id}-name-error`}>
                {checked && !name.trim() ? t("fields.nameMissing") : null}
              </FieldMessage>
            </label>
            <label
              htmlFor={`${id}-groupNames`}
              className="flex flex-col gap-1.5"
            >
              {t("fields.groupNames")}
              <Input
                aria-invalid={(checked && !!problem) || undefined}
                aria-describedby={`${id}-groupNames-error`}
                id={`${id}-groupNames`}
                value={line}
                placeholder={t("fields.groupExample")}
                onChange={(event) => setLine(event.target.value)}
              />
              <FieldMessage id={`${id}-groupNames-error`}>
                {checked && problem ? t(problem) : null}
              </FieldMessage>
            </label>
          </>
        )}
      </div>
    ),
  };
}
