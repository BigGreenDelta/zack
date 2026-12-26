import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { OpInput, OpOutput } from "@zack/core";
import { useCallback, useMemo } from "react";
import { ApiError, op, opQuery } from "../lib/api";
import {
  type Options,
  useSharedMarkdown,
} from "../wiki/editor/useSharedMarkdown";

export type Target = OpInput<"draft.get">;
export type Snapshot = OpOutput<"draft.get">;
type Text = { bodyMd: string; updatedAt: string };
type WithDraft<Row> = Row & { snapshot?: Snapshot };
export const draftText = (s: Snapshot) => s.draft?.text ?? s.published;
const text = (row: WithDraft<Text>) =>
  row.snapshot ? draftText(row.snapshot) : row.bodyMd;
const version = (row: WithDraft<Text>) => {
  const draft = row.snapshot?.draft;
  return draft
    ? draft.revision + Number(new Date(row.updatedAt))
    : row.updatedAt;
};

type DraftOptions<Row> = Omit<Options<Row>, "write" | "text" | "version"> & {
  target: Target;
  writeFields?: Options<Row>["write"];
};

/** Leave the published row in its own cache. Only the editor and the
 * presence anchors use the shared draft as their Markdown baseline. */
export function useDraft<Row extends Text>({
  target,
  writeFields,
  ...options
}: DraftOptions<Row>) {
  const { editor, value, manual } = options;
  const client = useQueryClient();
  const { kind, id } = target;
  const query = useMemo(() => opQuery("draft.get", { kind, id }), [kind, id]);
  const { data } = useQuery({
    ...query,
    enabled: !manual,
    staleTime: 0,
    refetchInterval: kind === "rules" ? 3000 : false,
  });
  const snapshot = manual ? undefined : data;
  const refresh = useCallback(() => {
    void client.invalidateQueries({ queryKey: query.queryKey });
  }, [client, query]);
  const remember = useCallback(
    (next: Snapshot) => {
      // A read begun before our write may still be in flight.
      void client.cancelQueries({ queryKey: query.queryKey });
      client.setQueryData(query.queryKey, next);
    },
    [client, query],
  );
  const live = useMemo(() => ({ ...value, snapshot }), [value, snapshot]);
  const shared = useSharedMarkdown<WithDraft<Row>>({
    ...options,
    value: live,
    paused: () => !!snapshot?.draft?.clash || !!options.paused?.(),
    text,
    version,
    older: (next, old) =>
      !!options.older?.(next, old) ||
      (!manual && next.snapshot !== client.getQueryData(query.queryKey)),
    async write(old, body) {
      const { snapshot: previous, ...published } = old;
      const fields = await writeFields?.(published as Row, body);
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
        const result = await op("draft.save", {
          ...target,
          replaces: text(old),
          text: body,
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
      target,
      snapshot,
      remember,
      refresh,
      settle: shared.settle,
      current: () => base.current.snapshot,
      pending: shared.pending,
      reconcile: (next: Snapshot) =>
        shared.reconcile({ ...base.current, snapshot: next }, false),
      blocked: shared.blocked,
      editor,
    },
  };
}
