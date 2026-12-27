import { lazy, Suspense } from "react";
import type { CommentKey } from "../drafts/localWords";
import type { Comment } from "../drafts/pendingComments";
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
  replyTo?: CommentKey;
  comments?: Comment[];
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

/** After Edit, letters belong to a text field even while the code loads. */
export function CommentLoading({
  edit,
  placeholder,
}: Pick<CommentProps, "edit" | "placeholder">) {
  if (!edit)
    return <div className="well h-12 rounded-[24px]" aria-busy="true" />;
  return (
    <textarea
      readOnly
      data-comment-draft=""
      ref={focusIfIdle}
      aria-busy="true"
      aria-label={placeholder}
      className="well block h-12 w-full resize-none rounded-[24px]"
    />
  );
}

/** Keep the page editor out of the task list and inbox bundles. */
export function CommentBox(props: CommentProps) {
  return (
    <Suspense fallback={<CommentLoading {...props} />}>
      <Editor {...props} />
    </Suspense>
  );
}
