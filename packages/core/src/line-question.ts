import { z } from "zod";

const words = (max: number) =>
  z
    .string()
    .max(max)
    .refine((s) => !!s.trim() && !/[\0\p{Cs}]/u.test(s));

export const lineQuestion = z.strictObject({
  header: words(64).optional(),
  prompt: words(800),
  multiple: z.literal(true).optional(),
  options: z
    .array(
      z.strictObject({
        label: words(60),
        description: words(100).optional(),
      }),
    )
    .min(2)
    .max(8)
    .refine(
      (options) =>
        new Set(options.map(({ label }) => label.trim())).size ===
        options.length,
    ),
});
export const questionList = z.array(lineQuestion).min(1).max(4);
export type LineQuestion = z.infer<typeof lineQuestion>;

export function questionText({ header, prompt, options }: LineQuestion) {
  return [
    header,
    prompt,
    ...options.map(
      ({ label, description }, i) =>
        `${i + 1}. ${label}${description ? ` - ${description}` : ""}`,
    ),
  ]
    .filter(Boolean)
    .join("\n");
}
