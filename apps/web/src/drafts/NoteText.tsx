import { useQuery } from "@tanstack/react-query";
import {
  lazy,
  type ReactNode,
  type Ref,
  Suspense,
  useMemo,
  useState,
} from "react";
import { useT } from "../i18n";
import { ApiError, opQuery } from "../lib/api";
import { StoredText } from "../markdown/StoredText";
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
  onCreate?: () => void;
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
  heading,
}: Labels & {
  kind: Exclude<Target["kind"], "page" | "task" | "rules">;
  id: string;
  text: string | null;
  ref?: Ref<Flush>;
  readOnly?: boolean;
  heading?: ReactNode;
}) {
  const target = { kind, id };
  const { data, error } = useQuery({
    ...opQuery("draft.get", target),
    enabled: !readOnly,
    retry: false,
  });
  const published = data?.published ?? text ?? "";
  const value = useMemo(
    () => ({ bodyMd: published, updatedAt: "" }),
    [published],
  );
  const reader = text?.trim() ? <StoredText>{text}</StoredText> : null;
  const section = (content: ReactNode) =>
    heading && content ? (
      <section>
        {heading}
        {content}
      </section>
    ) : (
      content
    );
  if (
    readOnly ||
    !data ||
    (error instanceof ApiError && error.code !== "internal")
  )
    return section(reader);
  return section(
    <Suspense fallback={reader}>
      <DraftEditor
        key={id}
        target={target}
        ref={ref}
        value={value}
        label={label}
        placeholder={placeholder ?? label}
      />
    </Suspense>,
  );
}

export function useNewNotes() {
  const t = useT();
  const [text, setText] = useState("");
  const [open, setOpen] = useState(false);
  const [uploads, setUploads] = useState(0);
  const label = t("errors.fieldIdeaNotes");
  return {
    value: text || undefined,
    uploading: uploads > 0,
    clear() {
      setText("");
      setOpen(false);
    },
    field: (
      <details
        className="min-w-0 w-full text-meta text-text-2"
        open={open}
        onToggle={(e) => setOpen(e.currentTarget.open)}
      >
        <summary className="cursor-pointer py-1">{label}</summary>
        {(open || uploads > 0) && (
          <NewText
            label={label}
            value={text}
            onChange={setText}
            onUploads={(delta) => setUploads((n) => n + delta)}
          />
        )}
      </details>
    ),
  };
}

/** Keep the mark outside the title's ellipsis. */
export function MarkedTitle({
  title,
  show,
}: {
  title: string;
  show?: boolean;
}) {
  return (
    <span className="flex min-w-0 items-center">
      <span className="truncate">{title}</span>
      <TextMark show={show} />
    </span>
  );
}

export function TextMark({ show }: { show?: boolean }) {
  const t = useT();
  return show ? (
    <span className="ml-1.5 inline-block shrink-0 whitespace-nowrap rounded-full bg-bernstein/15 px-2 text-[12px] font-medium text-bernstein">
      {t("publish.textDraft")}
    </span>
  ) : null;
}
