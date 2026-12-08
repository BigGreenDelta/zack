import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { CardStack } from "../../inbox/CardStack";
import { buildCards } from "../../inbox/model";
import { PushHint } from "../../inbox/PushHint";
import { shellQueries } from "../../shell/data";
import { taskQuery } from "../../tasks/queries";

export const Route = createFileRoute("/_app/inbox")({
  // The first cards render complete, without a second round trip.
  loader: async ({ context: { queryClient } }) => {
    const items = await queryClient.query(shellQueries.inbox);
    await Promise.all(
      buildCards(items)
        .slice(0, 3)
        .map((card) =>
          queryClient.query(taskQuery(card.num)).catch(() => null),
        ),
    );
  },
  head: () => ({ meta: [{ title: "Inbox · Zack" }] }),
  component: Inbox,
});

function Inbox() {
  const items = useQuery(shellQueries.inbox).data ?? [];
  return (
    <div className="flex min-h-full flex-col items-center justify-center overflow-x-clip px-4 py-10 max-sm:py-6">
      <h1 className="sr-only">Inbox</h1>
      <PushHint unread={items.length} />
      <CardStack items={items} />
    </div>
  );
}
