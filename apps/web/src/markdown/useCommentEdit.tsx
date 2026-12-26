import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { op, opKey } from "../lib/api";
import type { TextFields } from "../tasks/panel/Editors";
import { CommentBox, focusIfIdle } from "./CommentBox";

type Comment = {
  id: string;
  body: string;
  editedAt: string | null;
  canEdit: boolean;
};

export function useCommentEdit<C extends Comment>(
  kind: "task" | "idea",
  comments: C[],
  fields?: TextFields,
) {
  const client = useQueryClient();
  const language = useLanguage();
  const t = useT();
  // Keep the original even when a live update replaces the query result.
  const [base, setBase] = useState<(C & { drafts: string[] }) | null>(null);
  const returnTo = useRef<string | null>(null);
  // Keep the keyed editor mounted if a live refresh drops the comment.
  const missing = base && !comments.some((c) => c.id === base.id);
  const cancel = () => {
    returnTo.current = base?.id ?? null;
    setBase((current) => (current === base ? null : current));
  };
  function hide() {
    if (
      fields?.editingComment() &&
      !window.confirm(t("webTasks.discardComment"))
    )
      return false;
    setBase(null);
    return true;
  }
  function actions(comment: C, writable = true) {
    if (missing && comment.id === base.id)
      return <span role="alert">{t("webTasks.commentGone")}</span>;
    const time =
      comment.editedAt &&
      t("webTasks.editedAt", {
        time: new Date(comment.editedAt).toLocaleString(language),
      });
    return (
      <>
        {comment.editedAt && time && (
          <time
            className="text-[12px] text-text-3"
            dateTime={comment.editedAt}
            title={time}
          >
            <span aria-hidden="true">{t("webTasks.edited")}</span>
            <span className="sr-only">{time}</span>
          </time>
        )}
        {(!base || missing) && writable && comment.canEdit && (
          <button
            type="button"
            ref={(button) => {
              if (button && returnTo.current === comment.id) {
                returnTo.current = null;
                focusIfIdle(button);
              }
            }}
            className="press text-[12px] font-medium text-strom hover-fine:underline pointer-coarse:min-h-11"
            onClick={() => {
              if (!base || hide()) setBase({ ...comment, drafts: [] });
            }}
          >
            {t("webTasks.editComment")}
          </button>
        )}
      </>
    );
  }
  function editor(comment: Comment) {
    if (base?.id !== comment.id) return null;
    return (
      <CommentBox
        fields={fields}
        key={`${base.id}:${base.editedAt}`}
        placeholder={t("webTasks.writeComment")}
        edit={{
          body: base.body,
          drafts: base.drafts,
          resume: (body, editedAt, draft) =>
            setBase({
              ...base,
              body,
              editedAt,
              drafts: [...new Set([draft, ...base.drafts])],
            }),
          cancel,
        }}
        send={async (text) => {
          const input = {
            id: base.id,
            replaces: base.body,
            editedAt: base.editedAt,
            text,
          };
          if (kind === "task") await op("comment.edit", input);
          else await op("idea.comment.edit", input);
          await client.invalidateQueries({
            queryKey: opKey(kind === "task" ? "comment.list" : "idea.get"),
          });
          cancel();
        }}
      />
    );
  }
  return {
    actions,
    editor,
    id: base?.id,
    hide,
    rows: missing ? [...comments, base] : comments,
  };
}
