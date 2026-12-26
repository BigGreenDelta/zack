import { lazy, Suspense } from "react";
import type { TextFields } from "../tasks/panel/Editors";

const Editor = lazy(() => import("./CommentEditor"));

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
