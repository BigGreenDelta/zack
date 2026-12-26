import { type QueryClient, queryOptions } from "@tanstack/react-query";
import type { OpInput } from "@zack/core";
import { op, opKey } from "../lib/api";
import type { DocItem } from "./model";

/**
 * The page lists of the wiki, whole: however many pages there are
 * (`doc.tree`). After the first load only the pages that changed are sent.
 */
type Show = NonNullable<OpInput<"doc.tree">["show"]>;
type PageList = {
  /** Names the server's list, so it can say what changed since. */
  stamp: string;
  pages: DocItem[];
  /** The server's list, while `pages` shows a change it has not confirmed. */
  base?: DocItem[];
};

/** At most one load per second while changes keep coming in. */
const pause = 1000;
type Loads = { at: number; next?: Promise<PageList>; go?: () => void };
const loads = new WeakMap<QueryClient, Map<Show, Loads>>();
function loadsOf(client: QueryClient, show: Show) {
  const all = loads.get(client) ?? new Map<Show, Loads>();
  loads.set(client, all);
  const own = all.get(show) ?? { at: 0 };
  all.set(show, own);
  return own;
}

// Below "doc.list", so whatever refreshes that list refreshes these too.
const listKey = (show: Show) => [...opKey("doc.list"), "all", show] as const;

const listQuery = (show: Show) =>
  queryOptions({
    queryKey: listKey(show),
    queryFn: ({ client }) => load(client, show),
    select: pagesOf,
  });
const pagesOf = (list: PageList) => list.pages;

/** The page tree: published pages, neither archived nor faded. */
// A draft on another page deliberately sends no workspace event.
export const docsQuery = { ...listQuery("pages"), refetchInterval: 30_000 };
/** The archived pages, for "Archiv (n)". */
export const archiveQuery = listQuery("archived");
/** Drafts, faded pages and pages to check, for "Ruhend & Verblasst". */
export const restingQuery = listQuery("resting");

/** A reminder can outlive a rename or a move out of the ordinary tree. */
export async function draftPage(client: QueryClient, id: string) {
  for (const query of [docsQuery, restingQuery, archiveQuery]) {
    const { pages } = await client.fetchQuery({ ...query, staleTime: 0 });
    const page = pages.find((row) => row.id === id);
    if (page) return page;
  }
}

function load(client: QueryClient, show: Show): Promise<PageList> {
  if (typeof window === "undefined") return fetchList(client, show);
  const own = loadsOf(client, show);
  if (own.next) return own.next;
  const start = () => {
    own.at = Date.now();
    own.next = undefined;
    return fetchList(client, show);
  };
  const wait = own.at + pause - Date.now();
  if (wait <= 0) return start();
  own.next = new Promise<void>((resolve) => {
    own.go = resolve;
    setTimeout(resolve, wait);
  }).then(start);
  return own.next;
}

async function fetchList(client: QueryClient, show: Show): Promise<PageList> {
  const have = client.getQueryData<PageList>(listKey(show));
  const base = have?.base ?? have?.pages;
  const answer = await op("doc.tree", {
    show,
    ...(have?.stamp ? { known: have.stamp } : {}),
  });
  if (answer.pages) return { stamp: answer.stamp, pages: answer.pages };
  return {
    stamp: answer.stamp,
    pages: applyChanges(base ?? [], answer.changed, answer.gone),
  };
}

/**
 * The new list from the old one. The pages that did not change keep their
 * order, and each changed one names the page it now follows.
 */
export function applyChanges(
  pages: DocItem[],
  changed: (DocItem & { after: string | null })[],
  gone: string[],
): DocItem[] {
  if (!changed.length && !gone.length) return pages;
  const out = new Set([...gone, ...changed.map(({ id }) => id)]);
  const following = new Map(changed.map((page) => [page.after, page]));
  const list: DocItem[] = [];
  const follow = (id: string | null) => {
    for (let next = following.get(id); next; next = following.get(next.id)) {
      const { after: _, ...page } = next;
      list.push(page);
    }
  };
  follow(null);
  for (const page of pages) {
    if (out.has(page.id)) continue;
    list.push(page);
    follow(page.id);
  }
  return list;
}

/** The pages of the tree as they are on the screen now. */
export const cachedPages = (client: QueryClient) =>
  client.getQueryData<PageList>(docsQuery.queryKey)?.pages ?? [];

/** Shows a change before the server has confirmed it; returns the way back. */
export function patchPages(
  client: QueryClient,
  update: (pages: DocItem[]) => DocItem[],
) {
  const previous = client.getQueryData<PageList>(docsQuery.queryKey);
  if (previous)
    client.setQueryData<PageList>(docsQuery.queryKey, {
      stamp: previous.stamp,
      pages: update(previous.pages),
      base: previous.base ?? previous.pages,
    });
  return () => client.setQueryData<PageList>(docsQuery.queryKey, previous);
}

/** Loads the lists again right after one's own change, without the pause. */
export function refreshPages(client: QueryClient) {
  for (const own of loads.get(client)?.values() ?? []) {
    own.at = 0;
    own.go?.();
  }
  return client.invalidateQueries({ queryKey: opKey("doc.list") });
}
