import { infiniteQueryOptions } from "@tanstack/react-query";
import type { OpOutput } from "@zack/core";
import type { PlainKey } from "../../i18n";
import { op, opKey, opQuery } from "../../lib/api";

export type SavedRow = OpOutput<"source.list">[number];
type Saved = NonNullable<SavedRow["saved"]>;

const stateKey: Record<Saved["state"], PlainKey> = {
  waiting: "saved.waiting",
  sorting: "saved.sorting",
  sorted: "saved.sorted",
  failed: "saved.failed",
};
export const savedState = ({ state, held }: Saved) =>
  held ? "saved.held" : stateKey[state];

const page = 100;
/** The stored chats themselves: waiting first, urgent on top, sorted below. */
export const savedQuery = infiniteQueryOptions({
  queryKey: [...opKey("source.list"), "saved"],
  queryFn: ({ pageParam }) =>
    op("source.list", { saved: true, offset: pageParam, limit: page }),
  initialPageParam: 0,
  getNextPageParam: (last: SavedRow[], pages) =>
    last.length < page ? undefined : pages.length * page,
  // Sorting a chat sends no event to this page.
  refetchInterval: 30_000,
});

export const sourceQuery = (id: string) => opQuery("source.get", { id });

/**
 * The text of one source. It changes only when a secret is taken out, so it
 * stays out of the refresh that follows every change in the workspace: a long
 * chat is a megabyte.
 */
export const textQuery = (id: string, version: unknown) => ({
  queryKey: ["source-text", id, version] as const,
  queryFn: async () => (await op("source.get", { id, text: true })).text ?? "",
  staleTime: Number.POSITIVE_INFINITY,
});
