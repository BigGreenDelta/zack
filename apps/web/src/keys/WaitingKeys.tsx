import { useQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { useT } from "../i18n";
import { CardFrame } from "../inbox/CardFrame";
import type { CardOption, CardReply } from "../inbox/contract";
import { useKeyReviewCard, waitingKeyReview } from "../inbox/KeyReview";
import { compareCards } from "../inbox/order";
import { op, opKey } from "../lib/api";
import { useMe } from "../shell/data";

// A page can contain 50 unrelated questions and no approvals. Never
// share this filtered result with the Inbox's first-page cache.
export async function waitingKeys(me: string, read = op<"request.list">) {
  const keys = new Map<
    string,
    Awaited<ReturnType<typeof read>>["requests"][number]
  >();
  let before: string | null = null;
  do {
    const page = await read("request.list", {
      open: true,
      limit: 50,
      before: before ?? undefined,
    });
    for (const row of page.requests)
      if (waitingKeyReview(row, me)) keys.set(row.id, row);
    before = page.before;
  } while (before);
  return [...keys.values()];
}

/**
 * Key requests that wait for this person, on top of the Keys page: the same
 * card as in the Inbox (`useKeyReviewCard`), the same release and decline,
 * the same `request.answer`. Nothing shows while nothing waits.
 */
export function WaitingKeys() {
  const t = useT();
  const me = useMe();
  const build = useKeyReviewCard();
  const writing = useRef(new Set<string>());
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const open = useQuery({
    queryKey: [...opKey("request.list"), "waiting-keys", me.id],
    queryFn: () => waitingKeys(me.id),
    refetchInterval: 30_000,
  });
  if (open.isError)
    return (
      <div
        role="alert"
        className="mb-6 flex flex-wrap items-center gap-2 text-text"
      >
        {t("webInbox.loadFailed")}
        <button
          type="button"
          className="min-h-11 px-2 font-semibold text-strom-ink"
          onClick={() => void open.refetch()}
          disabled={open.isFetching}
        >
          {t("webInbox.reload")}
        </button>
      </div>
    );
  const cards = (open.data ?? [])
    .flatMap((row) => {
      const card = build(row, {
        key: `request:${row.id}`,
        type: "request",
        waiting: `@${row.from}`,
        due: row.deadline,
        at: row.createdAt,
        from: { handle: row.from, kind: "agent" },
        project: undefined,
        items: [],
      });
      return card ? [{ id: row.id, card }] : [];
    })
    .sort((a, b) => compareCards(a.card, b.card));
  if (!cards.length) return null;

  // Keep the card in place while saving. A second click must not fall
  // through onto the next request. useTaskActions reports write errors.
  const decide = async (id: string, run: () => Promise<unknown>) => {
    if (writing.current.has(id)) return;
    writing.current.add(id);
    setBusy(new Set(writing.current));
    try {
      await run().catch(() => undefined);
      await open.refetch();
    } finally {
      writing.current.delete(id);
      setBusy(new Set(writing.current));
    }
  };

  return (
    <section aria-labelledby="waiting-keys" className="mb-6 grid gap-3">
      <h2
        id="waiting-keys"
        className="px-1 text-meta font-semibold text-text-2"
      >
        {t("webKeys.waitingForYou", { count: cards.length })}
      </h2>
      {cards.map(({ id, card }) => (
        <div
          key={card.key}
          aria-busy={busy.has(id)}
          // Its decisions stay above the desks, however long the list of keys.
          className="rim relative overflow-hidden rounded-stack [--card-top:150px] [background:var(--card-face)] shadow-[var(--card-shadow)] md:[&>div]:max-h-[max(380px,calc(100dvh-var(--desks)-250px))]"
        >
          <CardFrame
            card={card}
            active={!busy.has(id)}
            detailOpen={false}
            onChoose={(option: CardOption) => {
              // Ticking a box is a step inside the card, not a decision.
              if (option.step) void option.run();
              else void decide(id, () => option.run());
            }}
            onReply={(reply: CardReply, value: string) =>
              decide(id, () => reply.run(value))
            }
            onToggleDetail={() => undefined}
          />
        </div>
      ))}
    </section>
  );
}
