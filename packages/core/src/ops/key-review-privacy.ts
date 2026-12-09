import type { request } from "../db/schema.ts";

type Approval = typeof request.$inferSelect.approval;

export function redactPriorRelease(approval: Approval): Approval {
  if (!approval) return approval;
  const review = approval.review;
  if (!review?.card?.items.some((item) => item.prior)) return approval;
  return {
    ...approval,
    payload: undefined,
    review: {
      ...review,
      card: {
        ...review.card,
        items: review.card.items.map(({ prior: _prior, ...item }) => item),
      },
    },
  };
}
