import { z } from "zod";

/** The longest preview of a call. The person has to read it in a chat. */
export const approvalText = 1000;

/** A tool call that waits for the person's Allow or Deny. */
export const lineApproval = z.object({
  id: z.guid(),
  run: z.string(),
  tool: z.string().min(1).max(128),
  text: z.string().max(approvalText),
  /** Something in the text is hidden or cut off. */
  partial: z.literal(true).optional(),
  /** The path in the text is outside the folder. */
  outside: z.literal(true).optional(),
  /** Only its name. */
  folder: z.string().min(1).max(255),
  until: z.iso.datetime({ offset: true }),
});
export type LineApproval = z.output<typeof lineApproval>;

/** "allow" runs this one call. Every other answer refuses it. */
export const approvalAnswer = z.object({
  kind: z.literal("approve"),
  id: z.guid(),
  answer: z.string().min(1).max(16),
});
export type ApprovalAnswer = z.output<typeof approvalAnswer>;
