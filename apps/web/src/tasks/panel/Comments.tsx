import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { taskSuggestionState } from "@zack/core/task-suggestion";
import { useState } from "react";
import { type PlainKey, useLanguage, useT } from "../../i18n";
import { errorText, op, opKey, opQuery } from "../../lib/api";
import { CommentBox } from "../../markdown/CommentBox";
import { StoredText } from "../../markdown/StoredText";
import { useCommentEdit } from "../../markdown/useCommentEdit";
import { useActors } from "../../shell/data";
import { ActorName, Avatar } from "../../ui/Avatar";
import { Button } from "../../ui/Button";
import { cx } from "../../ui/cx";
import { toast } from "../../ui/Toast";
import { type TaskDetail, timeAgo } from "../model";
import { suggestionConflict } from "../suggestion";
import type { TextFields } from "./Editors";

/** Comments by one author closer together than this read as one turn. */
const GROUP_MS = 5 * 60_000;

export const commentsQuery = (num: number) =>
  opQuery("comment.list", { id: num });
type Comment = OpOutput<"comment.list">[number];

const kindKey: Partial<Record<Comment["kind"], PlainKey>> = {
  blocker: "webTasks.commentBlocker",
  answer: "webTasks.commentAnswer",
};

/** Pending agent edits on a task, applied or dismissed by a human. */
export function Suggestions({ task }: { task: TaskDetail }) {
  const t = useT();
  const language = useLanguage();
  const { data } = useQuery(commentsQuery(task.num));
  const actors = useActors();
  const client = useQueryClient();
  const resolve = useMutation({
    mutationFn: ({ id, apply }: { id: string; apply: boolean }) =>
      op(apply ? "suggestion.apply" : "suggestion.dismiss", { id }),
    onSuccess: (_, { apply }) =>
      toast(
        apply
          ? t("webTasks.suggestionApplied")
          : t("webTasks.suggestionDismissed"),
      ),
    onError: (error) => toast.error(errorText(error, language)),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: opKey("comment.list") });
      void client.invalidateQueries({
        queryKey: opKey("task.get", { id: task.num }),
      });
      void client.invalidateQueries({ queryKey: opKey("task.list") });
    },
  });
  const open = (data ?? []).filter(
    (c) => c.kind === "suggestion" && !c.resolvedAt,
  );
  if (!open.length) return null;
  return (
    <section
      aria-label={t("webTasks.suggestionsAria")}
      className="flex flex-col gap-2"
    >
      {open.map((suggestion) => {
        const author = actors.byHandle.get(suggestion.author);
        const state = taskSuggestionState(task, suggestion.patch);
        const { conflict } = state;
        const pending = state.matches
          ? (suggestion.patch ?? {})
          : state.pending;
        return (
          <div key={suggestion.id} className="glass-tile rounded-card p-3.5">
            <p className="flex items-center gap-1.5 text-meta text-text-2">
              {author ? (
                <ActorName actor={author} className="text-text" />
              ) : (
                suggestion.author
              )}
              <span>{t("webTasks.suggestsChange")}</span>
            </p>
            {pending.title !== undefined && (
              <div className="mt-2 space-y-0.5">
                {task.title && task.title !== pending.title && (
                  <p className="text-meta text-text-3 line-through">
                    {task.title}
                  </p>
                )}
                <p className="text-body font-medium text-text">
                  {pending.title}
                </p>
              </div>
            )}
            {pending.body !== undefined && (
              <StoredText compact className="mt-1.5 text-meta text-text-2">
                {pending.body || t("webTasks.clearDescription")}
              </StoredText>
            )}
            {pending.side && (
              <p className="mt-1.5 text-meta text-text-2">
                {t(
                  pending.side === "sales"
                    ? "projectTaskSide.moveSales"
                    : "projectTaskSide.moveProduct",
                )}
              </p>
            )}
            {conflict && (
              <p className="mt-2 text-meta text-danger">
                {suggestionConflict(t)}
              </p>
            )}
            <div className="mt-3 flex flex-wrap gap-2">
              {!conflict && (
                <Button
                  size="sm"
                  variant="primary"
                  className="max-sm:h-11 max-sm:px-4 pointer-coarse:h-11 pointer-coarse:px-4"
                  disabled={resolve.isPending}
                  onClick={() =>
                    resolve.mutate({ id: suggestion.id, apply: true })
                  }
                >
                  {t("webTasks.apply")}
                </Button>
              )}
              <Button
                size="sm"
                variant="ghost"
                className="max-sm:h-11 max-sm:px-4 pointer-coarse:h-11 pointer-coarse:px-4"
                disabled={resolve.isPending}
                onClick={() =>
                  resolve.mutate({ id: suggestion.id, apply: false })
                }
              >
                {t("webTasks.discard")}
              </Button>
            </div>
          </div>
        );
      })}
    </section>
  );
}

/** Comments, oldest first, filterable by author (avatar toggles). */
export function Comments({
  task,
  fields,
}: {
  task: TaskDetail;
  fields?: TextFields;
}) {
  const t = useT();
  const language = useLanguage();
  const { data } = useQuery(commentsQuery(task.num));
  const actors = useActors();
  const [only, setOnly] = useState<string | null>(null);
  const rows = [...(data ?? [])]
    .filter((c) => c.kind !== "suggestion")
    .reverse();
  const edit = useCommentEdit("task", rows, fields);
  const comments = edit.rows;
  const authors = [...new Set(comments.map((c) => c.author))];
  // One formatter per thread, including long lists of agent comments.
  const exact = new Intl.DateTimeFormat(language, {
    dateStyle: "medium",
    timeStyle: "short",
  });
  const shown = only ? comments.filter((c) => c.author === only) : comments;
  // Empty comments stay quiet: the composer at the bottom is the only affordance.
  if (comments.length === 0) return null;
  return (
    <section aria-labelledby="comments-heading" className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <h3
          id="comments-heading"
          className="text-meta font-semibold text-text-2"
        >
          {t("webTasks.commentsHeading")}{" "}
          <span className="tabular font-normal text-text-3">
            {comments.length}
          </span>
        </h3>
        {authors.length > 1 && (
          <fieldset className="ml-auto flex items-center gap-1">
            <legend className="sr-only">{t("webTasks.filterByPerson")}</legend>
            {authors.map((handle) => {
              const actor = actors.byHandle.get(handle);
              const active = only === handle;
              return actor ? (
                <button
                  key={handle}
                  type="button"
                  aria-pressed={active}
                  title={t("webTasks.onlyPerson", {
                    name: actor.kind === "agent" ? actor.handle : actor.name,
                  })}
                  onClick={() => {
                    const hidesEdit =
                      !active &&
                      comments.some(
                        (c) => c.id === edit.id && c.author !== handle,
                      );
                    if (!hidesEdit || edit.hide())
                      setOnly(active ? null : handle);
                  }}
                  className={cx(
                    "press rounded-full p-0.5 outline-none transition-opacity duration-150 focus-visible:outline-solid",
                    only && !active ? "opacity-35" : "opacity-100",
                    active && "shadow-[0_0_0_1.5px_var(--color-strom)]",
                  )}
                >
                  <Avatar actor={actor} size="xs" />
                </button>
              ) : null;
            })}
          </fieldset>
        )}
      </div>
      <ol className="flex flex-col">
        {shown.map((comment, index) => {
          const author = actors.byHandle.get(comment.author);
          const agent = comment.actorKind === "agent";
          const kindLabelKey = kindKey[comment.kind];
          const previous = shown[index - 1];
          // Follow-ups by the same author within a few minutes read as one turn.
          const grouped =
            !!previous &&
            previous.author === comment.author &&
            !kindLabelKey &&
            Date.parse(comment.createdAt) - Date.parse(previous.createdAt) <
              GROUP_MS;
          const stamp = (
            <>
              <time
                dateTime={comment.createdAt}
                title={exact.format(new Date(comment.createdAt))}
                className="text-[12px] text-text-3 tabular-nums"
              >
                {timeAgo(comment.createdAt, undefined, language)}
              </time>
              {edit.actions(comment, task.status !== "trash")}
            </>
          );
          return (
            <li
              key={comment.id}
              className={cx(
                "group/comment grid grid-cols-[32px_minmax(0,1fr)] gap-x-3",
                index > 0 && (grouped ? "mt-1.5" : "mt-4"),
              )}
            >
              <span className="mt-0.5">
                {author && !grouped && <Avatar actor={author} size="md" />}
              </span>
              <div className="min-w-0">
                {grouped ? (
                  <p
                    className={
                      comment.editedAt || comment.canEdit
                        ? "flex items-baseline gap-2"
                        : "sr-only"
                    }
                  >
                    {stamp}
                  </p>
                ) : (
                  <p className="flex flex-wrap items-baseline gap-x-2 text-meta">
                    {author ? (
                      <ActorName
                        actor={author}
                        className="font-semibold text-text"
                      />
                    ) : (
                      <span className="font-semibold text-text">
                        {comment.author}
                      </span>
                    )}
                    {kindLabelKey && (
                      <span
                        className={cx(
                          "rounded-full px-2 py-px text-[12px] font-medium",
                          comment.kind === "blocker"
                            ? "tone-bernstein text-bernstein"
                            : "glass-chip text-text-2",
                        )}
                      >
                        {t(kindLabelKey)}
                      </span>
                    )}
                    {stamp}
                  </p>
                )}
                {edit.editor(comment) ?? (
                  <StoredText
                    taskRefs={comment.taskRefs}
                    compact
                    className={cx(
                      "text-body text-text",
                      grouped ? "mt-0" : "mt-1",
                      // An agent speaks from a quiet outlined tile, never a person's bare line.
                      agent &&
                        "rounded-[12px] bg-fill-1 px-3.5 py-2.5 shadow-[inset_0_0_0_1px_var(--color-line-strong)]",
                    )}
                  >
                    {comment.body}
                  </StoredText>
                )}
              </div>
            </li>
          );
        })}
      </ol>
    </section>
  );
}

/** The comment field at the bottom of the panel. Ctrl/⌘+Enter sends. */
/** The panel's composer; "Etwas anderes" on a choice focuses it. */
export const composerId = "task-composer";

/**
 * One line at the foot of the panel. Enter sends, Shift+Enter breaks the
 * line, the microphone dictates into it. The text clears on send and comes
 * back if sending fails, so typing on during a slow send loses nothing.
 */
export function CommentComposer({
  fields,
  num,
  placeholder,
}: {
  fields: TextFields;
  num: number;
  placeholder?: string;
}) {
  const t = useT();
  const client = useQueryClient();
  const { data } = useQuery(commentsQuery(num));
  return (
    <div className="relative shrink-0 px-6 pt-2 pb-[max(14px,var(--safe-bottom))] max-sm:px-5">
      <CommentBox
        fields={fields}
        key={num}
        replyTo={`task-comment:${num}`}
        comments={data}
        id={composerId}
        placeholder={placeholder ?? t("webTasks.writeComment")}
        send={(text) =>
          op("comment.add", { id: num, text }).finally(() =>
            client.invalidateQueries({ queryKey: opKey("comment.list") }),
          )
        }
      />
    </div>
  );
}
