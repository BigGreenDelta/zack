import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useLanguage, useT } from "../i18n";
import { op, opKey } from "../lib/api";
import type { TextFields } from "../tasks/panel/Editors";
import { CommentBox } from "./CommentBox";

type Comment = {
  id: string;
  body: string;
  editedAt: string | null;
  canEdit: boolean;
};

export function useCommentEdit(kind: "task" | "idea", fields?: TextFields) {
  const client = useQueryClient();
  const language = useLanguage();
  const t = useT();
  // Keep the original even when a live update replaces the query result.
  const [base, setBase] = useState<(Comment & { drafts: string[] }) | null>(
    null,
  );
  const cancel = () => setBase(null);
  function hide() {
    if (
      fields?.editingComment() &&
      !window.confirm(t("webTasks.discardComment"))
    )
      return false;
    cancel();
    return true;
  }
  function actions(comment: Comment, writable = true) {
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
        {!base && writable && comment.canEdit && (
          <button
            type="button"
            className="press text-[12px] font-medium text-strom hover-fine:underline pointer-coarse:min-h-11"
            onClick={() => setBase({ ...comment, drafts: [] })}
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
  return { actions, editor, id: base?.id, hide };
}
