import { useQuery } from "@tanstack/react-query";
import { useEffect, useId, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { errorText, opQuery } from "../lib/api";
import type { Project } from "../tasks/model";
import { Button } from "../ui/Button";
import { FieldMessage, Input } from "../ui/Input";

export function prefixProblem(value: string) {
  if (!value) return;
  if (value.length < 2) return "taskPrefix.short";
  if (!/^[A-Z][A-Z0-9]{1,9}$/i.test(value)) return "taskPrefix.invalid";
}

export function usePrefixSetting(
  name: string,
  parent?: Project,
  project?: Project,
  open = true,
) {
  const t = useT();
  const language = useLanguage();
  const id = useId();
  const [edit, setEdit] = useState<string>();
  const value = edit ?? project?.prefix ?? "";
  const changed = value !== (project?.prefix ?? "");
  const inherited =
    parent?.effectivePrefix ?? (!project?.prefix && project?.effectivePrefix);
  const problem = prefixProblem(value);
  const title = name.trim();
  const input = {
    slug: project?.slug,
    name: title || undefined,
    prefix: value || null,
  };
  const token = JSON.stringify(input);
  const [ready, setReady] = useState("");
  useEffect(() => {
    if (!open) {
      setEdit(undefined);
      return;
    }
    const timer = setTimeout(() => setReady(token), 200);
    return () => clearTimeout(timer);
  }, [open, token]);
  const query = useQuery({
    ...opQuery("project.prefix", input),
    enabled: open && !!(title || project) && !problem && ready === token,
    staleTime: 0,
    retry: false,
  });
  const preview = query.data;
  const error = problem
    ? t(problem)
    : query.error
      ? errorText(query.error, language)
      : preview && !preview.available
        ? t("taskPrefix.taken")
        : null;
  const count = preview?.changes ?? 0;
  const hint = !value
    ? inherited
      ? t("taskPrefix.inherited", { prefix: inherited })
      : t("taskPrefix.default")
    : count && !project?.prefix
      ? t("taskPrefix.range", {
          count,
          first: `${value}-1`,
          last: `${value}-${count}`,
        })
      : count
        ? t("taskPrefix.change", { count, prefix: value })
        : t("taskPrefix.example", { key: `${value}-1` });
  return {
    patch: changed ? { prefix: value || null } : {},
    blocked: changed && !!value && (!!error || !preview || query.isFetching),
    control: (
      <div className="flex flex-col gap-1.5">
        <label htmlFor={id} className="text-meta font-medium text-text-2">
          {t("taskPrefix.label")}
        </label>
        <div className="flex items-center gap-2">
          <Input
            id={id}
            autoComplete="off"
            spellCheck={false}
            value={value}
            placeholder={inherited || "Z"}
            aria-invalid={!!error}
            aria-describedby={`${id}-hint`}
            className="min-w-0 flex-1 font-mono"
            onChange={(event) => setEdit(event.target.value.toUpperCase())}
          />
          {value ? (
            <Button size="sm" variant="ghost" onClick={() => setEdit("")}>
              {t("taskPrefix.remove")}
            </Button>
          ) : (
            preview && (
              <Button size="sm" onClick={() => setEdit(preview.suggested)}>
                {t("taskPrefix.use", { prefix: preview.suggested })}
              </Button>
            )
          )}
        </div>
        {error ? (
          <FieldMessage id={`${id}-hint`}>{error}</FieldMessage>
        ) : (
          <p
            id={`${id}-hint`}
            aria-live="polite"
            className="text-meta text-text-3"
          >
            {hint}
          </p>
        )}
      </div>
    ),
  };
}
