import {
  type ExtractionInput,
  type ExtractionResult,
  type Extractor,
  extractionResultSchema,
} from "./index.ts";

const chunkSize = 60_000;
const overlap = 1_500;

export function normalizeEvidence(text: string) {
  return text.toLowerCase().replace(/\s+/gu, " ").trim();
}

function safeBoundary(text: string, index: number) {
  return /[\udc00-\udfff]/u.test(text.charAt(index)) ? index - 1 : index;
}

export async function extractBatches(
  extractor: Extractor,
  input: ExtractionInput,
): Promise<ExtractionResult> {
  const { text } = input.source;
  if (text.length <= chunkSize)
    return extractionResultSchema.parse(await extractor.extract(input));

  const tasks: ExtractionResult["tasks"] = [];
  const timeline = new Map<string, ExtractionResult["timeline"][number]>();
  const statuses = new Map<
    string,
    NonNullable<ExtractionResult["projectStatuses"]>[number]
  >();
  for (let start = 0; start < text.length; ) {
    let end = Math.min(start + chunkSize, text.length);
    if (end < text.length) {
      const newline = text.lastIndexOf("\n", end - 1);
      end = newline > end - overlap ? newline + 1 : safeBoundary(text, end);
    }
    const chunk = text.slice(start, end);
    const normalized = normalizeEvidence(chunk);
    const result = extractionResultSchema.parse(
      await extractor.extract({
        ...input,
        source: { ...input.source, text: chunk },
      }),
    );
    tasks.push(
      ...result.tasks.filter((draft) =>
        normalized.includes(normalizeEvidence(draft.evidence)),
      ),
    );
    for (const entry of result.timeline) {
      if (
        entry.evidence &&
        !normalized.includes(normalizeEvidence(entry.evidence))
      )
        continue;
      timeline.set(
        JSON.stringify([entry.project, normalizeEvidence(entry.title)]),
        entry,
      );
    }
    for (const status of result.projectStatuses ?? []) {
      if (
        status.evidence &&
        !normalized.includes(normalizeEvidence(status.evidence))
      )
        continue;
      statuses.set(status.project, status);
    }
    if (end === text.length) break;
    start = safeBoundary(text, end - overlap);
  }
  tasks.sort((a, b) => (b.confidence ?? 0) - (a.confidence ?? 0));
  const seen = new Set<string>();
  return {
    tasks: tasks.filter((task) => {
      const key = normalizeEvidence(task.title);
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    }),
    timeline: [...timeline.values()],
    projectStatuses: [...statuses.values()],
  };
}
