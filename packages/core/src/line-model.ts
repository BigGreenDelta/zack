import { z } from "zod";

export const modelName = z
  .string()
  .max(64)
  .regex(/^[a-zA-Z0-9][a-zA-Z0-9._[\]-]*$/);
export const effortName = modelName.max(16);
export const linePick = {
  model: modelName.optional(),
  effort: effortName.optional(),
};
export const lineChoices = z.object({
  ...linePick,
  models: z
    .array(
      z.object({
        value: modelName,
        label: z.string().min(1).max(40).optional(),
      }),
    )
    .max(12),
  efforts: z.array(effortName).max(8),
});
export type LineChoices = z.output<typeof lineChoices>;
export type LinePick = Pick<LineChoices, "model" | "effort">;
