import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpInput, OpOutput } from "@zack/core";
import { mergeMarkdown } from "@zack/core/merge-markdown";
import {
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
} from "react";
import { ApiError, op, opQuery } from "../lib/api";
import { publishChecks } from "../wiki/checks";
import {
  type Options,
  useSharedMarkdown,
} from "../wiki/editor/useSharedMarkdown";

import { additions, afterDiscard } from "./recovery";
import { LocalWords } from "./UnsavedText";

export type Target = OpInput<"draft.get">;
export type Snapshot = OpOutput<"draft.get">;
type Text = { bodyMd: string; updatedAt: string };
type WithDraft<Row> = Row & { snapshot?: Snapshot };
export const draftText = (s: Snapshot) => s.draft?.text ?? s.published;
const text = (row: WithDraft<Text>) =>
  row.snapshot ? draftText(row.snapshot) : row.bodyMd;
const noteVersions = new WeakMap<WithDraft<Text>, string>();
const version = (row: WithDraft<Text>) => {
  const draft = row.snapshot?.draft;
  // Notes have no timestamp in draft.get. Distinguish both fresh drafts
  // and published replacements without putting their text on the stream.
  if (!row.updatedAt) {
    // Direct writes can rebase a draft without advancing its revision.
    // Calculate the published version once per row, not on every key.
    const cached = noteVersions.get(row);
    if (cached) return cached;
    const source = row.snapshot?.published ?? row.bodyMd;
    let hash = 2166136261;
    for (let i = 0; i < source.length; i++)
      hash = Math.imul(hash ^ source.charCodeAt(i), 16777619);
    const token = `${draft?.revision ?? "published"}:${source.length}:${hash}`;
    noteVersions.set(row, token);
    return token;
  }
  return draft
    ? `draft:${draft.revision}:${Number(new Date(row.updatedAt))}`
    : row.updatedAt;
};

type DraftOptions<Row> = Omit<Options<Row>, "write" | "text" | "version"> & {
  target: Target;
  onRevoked?: (text?: string) => void;
  writeFields?: (
    row: Row,
    body: string | undefined,
    baseline: string,
  ) => ReturnType<Options<Row>["write"]>;
};

/** Leave the published row in its own cache. Only the editor and the
 * presence anchors use the shared draft as their Markdown baseline. */
export function useDraft<Row extends Text>({
  target,
  writeFields,
  onRevoked,
  ...options
}: DraftOptions<Row>) {
  const { editor, value, manual } = options;
  const client = useQueryClient();
  const { kind, id } = target;
  const query = useMemo(() => opQuery("draft.get", { kind, id }), [kind, id]);
  const store = useContext(LocalWords);
  const { data, error, isFetchedAfterMount } = useQuery({
    ...query,
    enabled: !manual,
    staleTime: 0,
    refetchInterval: kind === "page" || kind === "task" ? false : 3000,
  });
  const readOnly = useRef(manual);
  const snapshot = manual ? undefined : data;
  const refresh = useCallback(() => {
    void client.invalidateQueries({ queryKey: query.queryKey });
  }, [client, query]);
  const remember = useCallback(
    (next: Snapshot) => {
      if (readOnly.current) return;
      // A read begun before our write may still be in flight.
      void client.cancelQueries({ queryKey: query.queryKey });
      const before = client.getQueryData(query.queryKey);
      client.setQueryData(query.queryKey, next);
      if (kind === "page" || kind === "task" || kind === "rules") return;
      if (
        !!before?.draft === !!next.draft &&
        before?.published === next.published
      )
        return;
      if (kind === "contact")
        void client.invalidateQueries({ queryKey: ["crm"] });
      else {
        void client.invalidateQueries({ queryKey: ["op", `${kind}.list`] });
        if (kind !== "routine")
          void client.invalidateQueries({ queryKey: ["op", `${kind}.get`] });
        if (kind !== "idea")
          void client.invalidateQueries({ queryKey: ["op", "asset.overview"] });
      }
    },
    [client, query, kind],
  );
  const live = useMemo(() => ({ ...value, snapshot }), [value, snapshot]);
  const shared = useSharedMarkdown<WithDraft<Row>>({
    ...options,
    value: live,
    local: manual
      ? undefined
      : {
          store,
          key: `${kind}:${id ?? ""}`,
          ready: !!snapshot && isFetchedAfterMount && !error,
          error,
        },
    recover: (old, source, next) =>
      old.snapshot?.draft && next.snapshot?.draft === null
        ? (mine) => afterDiscard(source, mine, text(next))
        : null,
    paused: () => !!snapshot?.draft?.clash || !!options.paused?.(),
    text,
    version,
    older: (next, old) =>
      !!options.older?.(next, old) ||
      (!manual && next.snapshot !== client.getQueryData(query.queryKey)),
    async write(old, body) {
      const { snapshot: previous, ...published } = old;
      const fields = await writeFields?.(published as Row, body, text(old));
      if (fields === "retry") return fields;
      if (fields && "stale" in fields) {
        const next = await op("draft.get", target);
        remember(next);
        return { stale: { ...fields.stale, snapshot: next } };
      }
      const row = fields?.saved ?? old;
      if (body === undefined)
        return fields ? { saved: { ...row, snapshot: old.snapshot } } : null;
      const draft = previous?.draft;
      try {
        const immediate = fields && row.bodyMd !== old.bodyMd;
        // Notes have no separate compare-and-set writer. Send only uniquely
        // matched ticks with the save that owns the publication guard.
        const checks =
          kind === "page" || kind === "rules" || kind === "task"
            ? undefined
            : publishChecks(previous?.published ?? old.bodyMd, text(old), body);
        const result = await op("draft.save", {
          ...target,
          ...(checks !== undefined && {
            checks: {
              before: previous?.published ?? old.bodyMd,
              after: checks,
            },
          }),
          // The immediate write already rebased the server draft on its ticks.
          replaces: immediate
            ? (mergeMarkdown(old.bodyMd, text(old), row.bodyMd) ?? text(old))
            : text(old),
          // The editor strips trailing newlines. A tick alone should not
          // leave a draft whose only change is the missing line ending.
          text:
            immediate && !draft && row.bodyMd.replace(/\n+$/, "") === body
              ? row.bodyMd
              : body,
          revision: draft?.revision ?? null,
          draftId: draft?.id,
        });
        const next = { published: result.published, draft: result.draft };
        remember(next);
        const saved = { ...row, snapshot: next };
        return result.status === "clash" ? { stale: saved } : { saved };
      } catch (error) {
        if (!(error instanceof ApiError && error.code === "conflict"))
          throw error;
        const next = await op("draft.get", target);
        remember(next);
        return { stale: { ...row, snapshot: next } };
      }
    },
  });
  // A paused timer may have fired while someone else resolved the clash.
  const clash = !!snapshot?.draft?.clash;
  const { pending, schedule } = shared;
  const paused = useRef(clash);
  useEffect(() => {
    if (
      paused.current &&
      !manual &&
      !clash &&
      (pending() !== undefined || options.dirty?.())
    )
      schedule();
    paused.current = clash;
  }, [manual, clash, pending, schedule, options.dirty]);
  const { status, save } = shared;
  useEffect(() => {
    if (status !== "error" || manual) return;
    const retry = () => void save();
    window.addEventListener("online", retry);
    return () => window.removeEventListener("online", retry);
  }, [manual, save, status]);
  // Never turn the whole shared text into a View user's suggestion.
  useLayoutEffect(() => {
    if (!readOnly.current && manual) {
      const pending = shared.pending();
      onRevoked?.(pending && additions(text(shared.base.current), pending));
      shared.reset(live);
      void client.resetQueries({ queryKey: query.queryKey, exact: true });
    }
    readOnly.current = manual;
  }, [manual, onRevoked, shared, live, client, query]);
  const { base } = shared;
  const anchors = useMemo(
    () => ({
      get current() {
        return { bodyMd: text(base.current), updatedAt: version(base.current) };
      },
    }),
    [base],
  );
  return {
    ...shared,
    anchors,
    refresh,
    draft: {
      discardRestored: shared.discardRestored,
      target,
      snapshot,
      remember,
      refresh,
      settle: shared.settle,
      current: () => base.current.snapshot,
      pending: shared.pending,
      reconcile: (next: Snapshot, submitted?: string) => {
        if (readOnly.current) return;
        // Preserve typing during a resolution request.
        const changed = shared.pending() !== submitted;
        // Resolving the text must not reset a separately edited title.
        const keep = changed || !!options.dirty?.();
        shared.reconcile(
          { ...base.current, snapshot: next },
          keep,
          changed ? undefined : draftText(next),
        );
        if (keep) shared.schedule();
        else shared.setStatus("idle");
      },
      blocked: shared.blocked,
      editor,
    },
  };
}
