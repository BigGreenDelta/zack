import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { CardStack } from "../../inbox/CardStack";
import { DigestCard, latestDigest } from "../../inbox/InboxDigest";
import { buildCards } from "../../inbox/model";
import { PushHint } from "../../inbox/PushHint";
import { shellQueries } from "../../shell/data";
import { PageHeader } from "../../shell/PageHeader";
import { taskQuery } from "../../tasks/queries";
import { InboxTime } from "../../time/InboxTime";

export const Route = createFileRoute("/_app/inbox")({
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
  const items = useQuery(shellQueries.inbox).data ?? [];
  const digest = latestDigest(items);
  return (
    <div className="mx-auto flex min-h-full w-full max-w-[604px] flex-col overflow-x-clip px-[22px] pb-10">
      <PageHeader title="Inbox" className="pb-1 max-md:pb-1" />
      <PushHint unread={items.length} />
      <InboxTime items={items} />
      {digest && <DigestCard item={digest} />}
      <CardStack items={items} />
    </div>
  );
}
