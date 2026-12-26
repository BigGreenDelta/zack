import { lazy, Suspense } from "react";
import type { TextFields } from "../tasks/panel/Editors";

const Editor = lazy(() => import("./CommentEditor"));

/** An editor or request may finish loading while another field is in use. */
export function focusIfIdle(target: { focus(): void } | null) {
  const active = document.activeElement;
  if (
    active instanceof HTMLElement &&
    (active.isContentEditable || active.matches("input, textarea, select"))
  )
    return;
  target?.focus();
}

export type CommentProps = {
  fields?: TextFields;
  id?: string;
  placeholder: string;
  edit?: {
    body: string;
    drafts: string[];
    resume: (body: string, editedAt: string | null, draft: string) => void;
    cancel: () => void;
  };
  send: (body: string) => Promise<unknown>;
};

/** Keep the page editor out of the task list and inbox bundles. */
export function CommentBox(props: CommentProps) {
  return (
    <Suspense
      fallback={<div className="well h-12 rounded-[24px]" aria-busy="true" />}
    >
      <Editor {...props} />
    </Suspense>
  );
}
