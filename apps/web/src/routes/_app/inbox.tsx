import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { CardStack } from "../../inbox/CardStack";
import { buildCards } from "../../inbox/model";
import { PushHint } from "../../inbox/PushHint";
import { RequestCards } from "../../inbox/RequestCards";
import { shellQueries } from "../../shell/data";
import { PageColumn, PageHeader } from "../../shell/PageHeader";
import { taskQuery } from "../../tasks/queries";
import { InboxTime } from "../../time/InboxTime";
import { isTimeRecord } from "../../time/inbox-records";

export const Route = createFileRoute("/_app/inbox")({
  validateSearch: (search: Record<string, unknown>): { r?: string } =>
    typeof search.r === "string" && /^[a-f0-9-]{36}$/i.test(search.r)
      ? { r: search.r }
      : {},
  // The first cards render complete, without a second round trip.
  loader: async ({ context: { queryClient } }) => {
    const items = await queryClient.query(shellQueries.inbox);
    await Promise.all(
      buildCards(items)
        .slice(0, 3)
        .map((card) =>
          card.num == null
            ? null
            : queryClient.query(taskQuery(card.num)).catch(() => null),
        ),
    );
  },
  head: () => ({ meta: [{ title: "Inbox · Zack" }] }),
  component: Inbox,
});

function Inbox() {
  const { r } = Route.useSearch();
  const all = useQuery(shellQueries.inbox).data ?? [];
  // Records are noted, not counted: only what waits for you counts.
  const items = all.filter((item) => !isTimeRecord(item));
  const review = items.find((item) => item.reviewAreas);
  return (
    <PageColumn className="flex min-h-full flex-col overflow-x-clip pb-10">
      <PageHeader
        title="Inbox"
        meta={
          items.length > 0
            ? `${items.length} ${items.length === 1 ? "Karte wartet" : "Karten warten"} auf dich`
            : "Was dich braucht, eine Karte nach der anderen"
        }
      />
      <div className="mx-auto flex w-full max-w-[560px] flex-1 flex-col">
        <PushHint unread={items.length} />
        <InboxTime items={all} />
        <RequestCards items={items} selected={r} />
        {((!review && !r && !items.some((item) => item.requestId)) ||
          buildCards(items).length > 0) && <CardStack items={items} />}
      </div>
    </PageColumn>
  );
}
