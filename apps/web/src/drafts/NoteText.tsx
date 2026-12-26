import { useQuery } from "@tanstack/react-query";
import { lazy, type Ref, Suspense, useMemo } from "react";
import { opQuery } from "../lib/api";
import StaticText from "../markdown/StaticText";
import type { Flush } from "./DraftEditor";
import type { Target } from "./useDraft";

const DraftEditor = lazy(() => import("./DraftEditor"));
const NewEditor = lazy(async () => ({
  default: (await import("./DraftEditor")).NewText,
}));

type Labels = { label: string; placeholder?: string };

export function NewText({
  placeholder,
  ...props
}: Labels & {
  value: string;
  onChange: (text: string) => void;
  onUploads: (delta: number) => void;
}) {
  return (
    <Suspense fallback={<span>{props.value || placeholder}</span>}>
      <NewEditor {...props} placeholder={placeholder ?? props.label} />
    </Suspense>
  );
}

/** Use the server's Edit check for the entire record, including linked
 * projects. Readers see only the published Markdown, also while loading. */
export function NoteText({
  kind,
  id,
  text,
  label,
  placeholder,
  ref,
  readOnly,
}: Labels & {
  kind: Exclude<Target["kind"], "page" | "task" | "rules">;
  id: string;
  text: string | null;
  ref?: Ref<Flush>;
  readOnly?: boolean;
}) {
  const target = { kind, id };
  const { data, isError } = useQuery({
    ...opQuery("draft.get", target),
    enabled: !readOnly,
    retry: false,
  });
  const published = data?.published ?? text ?? "";
  const value = useMemo(
    () => ({ bodyMd: published, updatedAt: "" }),
    [published],
  );
  const reader = text ? (
    <StaticText source={text} compact={false} flattenTables={false} />
  ) : null;
  if (readOnly || !data || isError) return reader;
  return (
    <Suspense fallback={reader}>
      <DraftEditor
        key={id}
        target={target}
        ref={ref}
        value={value}
        label={label}
        placeholder={placeholder ?? label}
      />
    </Suspense>
  );
}
