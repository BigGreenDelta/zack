import { z } from "zod";

const field = (limit: number) =>
  z
    .string()
    .min(1)
    .max(limit)
    .refine((s) => !/[\0\ud800-\udfff]/u.test(s));

export const draftFields = {
  kind: z.literal("draft"),
  link: z.guid(),
  key: z.uuid(),
  prompt: field(2000),
  text: field(12000),
  instruction: field(2000).optional(),
};

export const draftTurn = z.strictObject({
  ...draftFields,
  run: z.uuid(),
  expiresAt: z.iso.datetime(),
});
export type DraftTurn = z.output<typeof draftTurn>;

const receipt = draftTurn.pick({ kind: true, run: true, key: true });
export const draftAnswer = z.union([
  receipt.extend({ text: field(4000) }),
  receipt.extend({
    reason: z.enum(["unsafe", "failed", "sign_in", "timeout", "missing"]),
  }),
]);
export type DraftAnswer = z.output<typeof draftAnswer>;
