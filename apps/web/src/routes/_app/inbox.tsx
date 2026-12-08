import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { countCards } from "../../inbox/registry";
import { Stack } from "../../inbox/Stack";
import { opQuery } from "../../lib/api";
import { shellQueries } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";

const text = {
  title: "Inbox",
  waiting: (count: number) =>
    count === 1 ? "1 Karte wartet auf dich" : `${count} Karten warten auf dich`,
  none: "Was dich braucht, eine Karte nach der anderen",
};

export const Route = createFileRoute("/_app/inbox")({
  validateSearch: (search: Record<string, unknown>): { r?: string } =>
    typeof search.r === "string" && /^[a-f0-9-]{36}$/i.test(search.r)
      ? { r: search.r }
      : {},
  // Every card renders complete on the first paint: what the rows only point
  // at (the agents' requests) is fetched with them, not after.
  loader: async ({ context: { queryClient } }) => {
    const items = await queryClient.query(shellQueries.inbox);
    if (items.some((item) => item.requestId))
      await queryClient
        .query(opQuery("request.list", { open: true, limit: 50 }))
        .catch(() => null);
  },
  head: () => ({ meta: [{ title: "Inbox · Zack" }] }),
  component: Inbox,
});

function Inbox() {
  const { r } = Route.useSearch();
  const items = useQuery(shellQueries.inbox).data ?? [];
  const count = countCards(items);
  return (
    <PageColumn className="flex min-h-full flex-col overflow-x-clip pb-10">
      <PageHeader
        title={text.title}
        meta={count > 0 ? text.waiting(count) : text.none}
      />
      <div className="mx-auto flex w-full max-w-[560px] flex-1 flex-col">
        <Stack items={items} focus={r} />
      </div>
    </PageColumn>
  );
}
