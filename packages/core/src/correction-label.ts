// Only generated task and comment labels. Keep the source identity, quotes
// and free text unchanged, including when the reader cannot see the prefix.
export function correctionTask(label?: string | null) {
  const number =
    /^(?:Z-(\d+) \[\w+\]|(?:Comment on|Kommentar an) Z-(\d+))$/.exec(
      label ?? "",
    );
  return number ? Number(number[1] ?? number[2]) : undefined;
}

export function correctionLabel(label: string, key: (num: number) => string) {
  const num = correctionTask(label);
  return num ? label.replace(`Z-${num}`, key(num)) : label;
}

export function correctionReason(
  reason: string | null,
  source: string | null | undefined,
  key: (num: number) => string,
) {
  return source && reason
    ? reason.replace(source, correctionLabel(source, key))
    : reason;
}
