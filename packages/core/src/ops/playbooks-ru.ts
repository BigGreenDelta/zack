type Texts = {
  name: string;
  whenToUse: string;
  hypothesisTemplate: string;
  metric: string;
  defaultThreshold: string;
  durationLabel: string;
  notice?: string | null;
  steps: readonly { title: string; body?: string | null }[];
};

/**
 * A built-in playbook that was saved with its untouched Russian texts, as if
 * it held the German ones: the resolver then takes it for what it is.
 */
export function readRussianAs<T extends Texts>(
  playbook: T,
  russian: Texts,
  original: Texts,
): T {
  const result = { ...playbook };
  for (const field of [
    "name",
    "whenToUse",
    "hypothesisTemplate",
    "metric",
    "defaultThreshold",
    "durationLabel",
    "notice",
  ] as const)
    if (playbook[field] === russian[field])
      Object.assign(result, { [field]: original[field] });
  const step = (field: "title" | "body", value?: string | null) => {
    const at = russian.steps.findIndex((one) => one[field] === value);
    return at < 0 ? value : original.steps[at]?.[field];
  };
  return {
    ...result,
    steps: playbook.steps.map((one) => ({
      ...one,
      title: step("title", one.title),
      ...(one.body == null ? {} : { body: step("body", one.body) }),
    })),
  };
}
