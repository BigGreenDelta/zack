/** A readable difference of two texts: whole lines, with the changed words marked. */
export type DiffPart = { text: string; changed: boolean };
export type DiffRow =
  | { type: "same" | "removed" | "added"; parts: DiffPart[] }
  | { type: "gap"; lines: number };

/** Unchanged lines kept around a change. */
const context = 2;
/** Beyond this many comparisons the changed middle is shown as replaced. */
const maxCells = 4_000_000;

type Step<T> = { type: "same" | "removed" | "added"; value: T };

/** The shortest list of removals and additions that turns `a` into `b`. */
function compare<T>(a: T[], b: T[], limit = maxCells): Step<T>[] {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  const step = (type: Step<T>["type"]) => (value: T) => ({ type, value });
  const left = a.slice(start, endA);
  const right = b.slice(start, endB);
  const middle: Step<T>[] = [];
  const width = right.length + 1;
  if (left.length * right.length > limit)
    middle.push(...left.map(step("removed")), ...right.map(step("added")));
  else {
    // The longest common part of every pair of tails.
    const common = new Uint32Array((left.length + 1) * width);
    for (let i = left.length - 1; i >= 0; i--)
      for (let j = right.length - 1; j >= 0; j--)
        common[i * width + j] =
          left[i] === right[j]
            ? common[(i + 1) * width + j + 1] + 1
            : Math.max(common[(i + 1) * width + j], common[i * width + j + 1]);
    let i = 0;
    let j = 0;
    while (i < left.length || j < right.length) {
      if (i < left.length && j < right.length && left[i] === right[j]) {
        middle.push({ type: "same", value: left[i++] });
        j++;
      } else if (
        j >= right.length ||
        (i < left.length &&
          common[(i + 1) * width + j] >= common[i * width + j + 1])
      )
        middle.push({ type: "removed", value: left[i++] });
      else middle.push({ type: "added", value: right[j++] });
    }
  }
  return [
    ...a.slice(0, start).map(step("same")),
    ...middle,
    ...a.slice(endA).map(step("same")),
  ];
}

const plain = (text: string, changed = false): DiffPart[] => [
  { text, changed },
];

/** Marks the words that differ, unless the two lines have little in common. */
function words(before: string, after: string): [DiffPart[], DiffPart[]] {
  const split = (line: string) =>
    line.match(/\s+|[\p{L}\p{N}_]+(?:[.:,]\p{N}+)*|./gu) ?? [];
  const steps = compare(split(before), split(after), 400_000);
  const same = steps.reduce(
    (sum, { type, value }) =>
      type === "same" && value.trim() ? sum + value.length : sum,
    0,
  );
  if (same * 5 < Math.max(before.length, after.length) * 2)
    return [plain(before), plain(after)];
  const side = (other: Step<string>["type"]) => {
    const parts: DiffPart[] = [];
    for (const { type, value } of steps) {
      if (type === other) continue;
      const changed = type !== "same";
      const last = parts.at(-1);
      if (last?.changed === changed) last.text += value;
      else parts.push({ text: value, changed });
    }
    return parts;
  };
  return [side("added"), side("removed")];
}

export function textDiff(before: string, after: string): DiffRow[] {
  const lines = (text: string) =>
    text === "" ? [] : text.replace(/\r\n?/g, "\n").split("\n");
  const steps = compare(lines(before), lines(after));
  const rows: DiffRow[] = [];
  for (let i = 0; i < steps.length; ) {
    let end = i;
    if (steps[i].type === "same") {
      while (steps[end]?.type === "same") end++;
      const run = steps.slice(i, end);
      const head = i === 0 ? 0 : context;
      const tail = end === steps.length ? 0 : context;
      const hidden = run.length - head - tail;
      // A gap that hides one line is longer than the line.
      const cut = hidden > 1;
      run.forEach(({ value }, index) => {
        if (!cut || index < head || index >= run.length - tail)
          rows.push({ type: "same", parts: plain(value) });
        else if (index === head) rows.push({ type: "gap", lines: hidden });
      });
    } else {
      while (steps[end] && steps[end].type !== "same") end++;
      const of = (type: Step<string>["type"]) =>
        steps
          .slice(i, end)
          .filter((step) => step.type === type)
          .map((step) => step.value);
      const removed = of("removed");
      const added = of("added");
      const pairs = removed
        .slice(0, added.length)
        .map((line, index) => words(line, added[index]));
      removed.forEach((line, index) => {
        rows.push({ type: "removed", parts: pairs[index]?.[0] ?? plain(line) });
      });
      added.forEach((line, index) => {
        rows.push({ type: "added", parts: pairs[index]?.[1] ?? plain(line) });
      });
    }
    i = end;
  }
  return rows;
}
