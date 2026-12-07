import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import { useState } from "react";
import { useMac } from "../../keyboard/registry";
import { errorText, op, opKey, opQuery } from "../../lib/api";
import { useActors } from "../../shell/data";
import { ActorName, Avatar } from "../../ui/Avatar";
import { Button } from "../../ui/Button";
import { cx } from "../../ui/cx";
import { FieldMessage, Textarea } from "../../ui/Input";
import { Kbd } from "../../ui/Kbd";
import { toast } from "../../ui/Toast";
import { type TaskDetail, timeAgo } from "../model";

export const commentsQuery = (num: number) =>
  opQuery("comment.list", { id: num });
type Comment = OpOutput<"comment.list">[number];

const kindText: Partial<Record<Comment["kind"], string>> = {
  blocker: "Blocker",
  answer: "Antwort",
};

/** Pending agent edits on a task, applied or dismissed by a human. */
export function Suggestions({ task }: { task: TaskDetail }) {
  const { data } = useQuery(commentsQuery(task.num));
  const actors = useActors();
  const client = useQueryClient();
  const resolve = useMutation({
    mutationFn: ({ id, apply }: { id: string; apply: boolean }) =>
      op(apply ? "suggestion.apply" : "suggestion.dismiss", { id }),
    onSuccess: (_, { apply }) => toast(apply ? "Übernommen." : "Verworfen."),
    onError: (error) => toast.error(errorText(error)),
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
    <section aria-label="Vorschläge" className="flex flex-col gap-2">
      {open.map((suggestion) => {
        const author = actors.byHandle.get(suggestion.author);
        return (
          <div
            key={suggestion.id}
            className="rounded-card border border-line-strong bg-white/[0.02] p-3"
          >
            <p className="flex items-center gap-1.5 text-meta text-text-2">
              {author ? (
                <ActorName actor={author} className="text-text" />
              ) : (
                suggestion.author
              )}
              <span>schlägt eine Änderung vor</span>
            </p>
            {suggestion.patch?.title !== undefined && (
              <p className="mt-2 text-body font-medium text-text">
                {suggestion.patch.title}
              </p>
            )}
            {suggestion.patch?.body !== undefined && (
              <p className="mt-1 text-meta whitespace-pre-wrap text-text-2">
                {suggestion.patch.body || "Beschreibung leeren"}
              </p>
            )}
            <div className="mt-3 flex gap-2">
              <Button
                size="sm"
                variant="secondary"
                disabled={resolve.isPending}
                onClick={() =>
                  resolve.mutate({ id: suggestion.id, apply: true })
                }
              >
                Übernehmen
              </Button>
              <Button
                size="sm"
                variant="ghost"
                disabled={resolve.isPending}
                onClick={() =>
                  resolve.mutate({ id: suggestion.id, apply: false })
                }
              >
                Verwerfen
              </Button>
            </div>
          </div>
        );
      })}
    </section>
  );
}

/** Comments, oldest first, filterable by author (avatar toggles). */
export function Comments({ task }: { task: TaskDetail }) {
  const { data } = useQuery(commentsQuery(task.num));
  const actors = useActors();
  const [only, setOnly] = useState<string | null>(null);
  const comments = [...(data ?? [])]
    .filter((c) => c.kind !== "suggestion")
    .reverse();
  const authors = [...new Set(comments.map((c) => c.author))];
  const shown = only ? comments.filter((c) => c.author === only) : comments;
  return (
    <section aria-labelledby="comments-heading" className="flex flex-col gap-3">
      <div className="flex items-center gap-2">
        <h3
          id="comments-heading"
          className="text-eyebrow font-medium uppercase text-text-3"
        >
          Kommentare
        </h3>
        {authors.length > 1 && (
          <fieldset className="ml-auto flex items-center gap-1">
            <legend className="sr-only">Nach Person filtern</legend>
            {authors.map((handle) => {
              const actor = actors.byHandle.get(handle);
              const active = only === handle;
              return actor ? (
                <button
                  key={handle}
                  type="button"
                  aria-pressed={active}
                  title={`Nur ${actor.kind === "agent" ? actor.handle : actor.name}`}
                  onClick={() => setOnly(active ? null : handle)}
                  className={cx(
                    "press rounded-full p-0.5 outline-none transition-opacity duration-150 focus-visible:ring-2 focus-visible:ring-chrome/50",
                    only && !active ? "opacity-35" : "opacity-100",
                    active && "ring-1 ring-text-2",
                  )}
                >
                  <Avatar actor={actor} size="xs" />
                </button>
              ) : null;
            })}
          </fieldset>
        )}
      </div>
      {shown.length === 0 ? (
        <p className="text-meta text-text-3">Noch keine Kommentare.</p>
      ) : (
        <ol className="flex flex-col gap-4">
          {shown.map((comment) => {
            const author = actors.byHandle.get(comment.author);
            const agent = comment.actorKind === "agent";
            return (
              <li
                key={comment.id}
                className={cx(
                  "flex gap-3",
                  agent && "border-l border-chrome/30 pl-3",
                )}
              >
                {author && (
                  <Avatar actor={author} size="sm" className="mt-0.5" />
                )}
                <div className="min-w-0 flex-1">
                  <p className="flex items-baseline gap-2 text-meta">
                    {author ? (
                      <ActorName
                        actor={author}
                        className="font-medium text-text"
                      />
                    ) : (
                      <span>{comment.author}</span>
                    )}
                    {kindText[comment.kind] && (
                      <span
                        className={
                          comment.kind === "blocker"
                            ? "text-warn"
                            : "text-text-2"
                        }
                      >
                        {kindText[comment.kind]}
                      </span>
                    )}
                    <time
                      dateTime={comment.createdAt}
                      className="text-[12px] text-text-3"
                    >
                      {timeAgo(comment.createdAt)}
                    </time>
                  </p>
                  <p className="mt-0.5 text-body break-words whitespace-pre-wrap text-text">
                    {comment.body}
                  </p>
                </div>
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}

/** The comment field at the bottom of the panel. Ctrl/⌘+Enter sends. */
export function CommentComposer({ num }: { num: number }) {
  const client = useQueryClient();
  const mac = useMac();
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const send = useMutation({
    mutationFn: (body: string) => op("comment.add", { id: num, text: body }),
    onSuccess: () => {
      setText("");
      setError(null);
    },
    onError: (failure) => setError(errorText(failure)),
    onSettled: () =>
      client.invalidateQueries({ queryKey: opKey("comment.list") }),
  });
  const submit = () => {
    const body = text.trim();
    if (body && !send.isPending) send.mutate(body);
  };
  return (
    <form
      className="border-t border-line bg-[rgb(16_19_25/0.6)] px-5 py-3"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <div className="flex items-end gap-2 rounded-card border border-line bg-raised px-3 py-2 focus-within:border-white/20">
        <Textarea
          bare
          aria-label="Kommentar"
          aria-invalid={!!error}
          placeholder="Kommentar schreiben"
          value={text}
          onChange={(event) => {
            setText(event.target.value);
            setError(null);
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
              event.preventDefault();
              submit();
            }
          }}
          className="max-h-40 min-h-6 overflow-y-auto text-body"
        />
        <Button
          type="submit"
          size="sm"
          variant={text.trim() ? "secondary" : "ghost"}
          disabled={!text.trim() || send.isPending}
          className="shrink-0"
        >
          Senden
          <Kbd keys={[mac ? "⌘" : "Ctrl", "↵"]} className="max-sm:hidden" />
        </Button>
      </div>
      <FieldMessage>{error}</FieldMessage>
    </form>
  );
}
