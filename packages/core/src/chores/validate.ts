import type { z } from "zod";
import { extractionResultSchema } from "../ai/index.ts";
import {
  type MemoryJob,
  type MemoryJobInput,
  type MemoryJobOutput,
  output,
} from "../ai/memory.ts";
import { filingOutput } from "./filing.ts";
import type { RequestData } from "./types.ts";

// Paths come from strict schemas and array indices. Never echo input, unknown
// keys, parser messages or model text into a correction prompt.
function issueNote(issue: z.core.$ZodIssue) {
  const field = issue.path.join(".") || "Answer";
  switch (issue.code) {
    case "too_big":
    case "too_small": {
      const bound =
        issue.code === "too_big"
          ? `at most ${issue.maximum}`
          : `at least ${issue.minimum}`;
      const unit =
        issue.origin === "array"
          ? " items"
          : issue.origin === "string"
            ? " characters"
            : "";
      return `${field} must have ${bound}${unit}.`;
    }
    case "invalid_type":
      return `${field} must be present with type ${issue.expected} where non-null.`;
    case "invalid_value":
      return `${field} must use a value listed in the schema.`;
    case "unrecognized_keys":
      return `${field} contains extra fields. Use only the schema's fields.`;
    case "invalid_format":
      return `${field} must match the required ${issue.format} format.`;
    default:
      return `${field} must match the schema.`;
  }
}

function decode(text: string) {
  // An older listener JSON-encoded even a string-valued structured_output.
  const parse = (s: string) => {
    const value = s.trim();
    if (!value.startsWith("```") || !value.endsWith("```"))
      return JSON.parse(value);
    const start = value.slice(3, 7).toLowerCase() === "json" ? 7 : 3;
    return JSON.parse(value.slice(start, -3).trim());
  };
  let raw = parse(text);
  if (typeof raw === "string") raw = parse(raw);
  if (
    raw &&
    Object.keys(raw).length === 1 &&
    Object.hasOwn(raw, "structured_output")
  )
    raw =
      typeof raw.structured_output === "string"
        ? parse(raw.structured_output)
        : raw.structured_output;
  return raw;
}

function shortenReason(reason: string) {
  const text = reason.trim();
  if (text.length <= 300 || text.length > 360) return text;
  let end = 0;
  for (const { index, segment } of new Intl.Segmenter(undefined, {
    granularity: "sentence",
  }).segment(text)) {
    const next = index + segment.trimEnd().length;
    if (next > 300) break;
    end = next;
  }
  return end ? text.slice(0, end) : text;
}

// Inspect parsed fields only. Strict schemas keep all names in this path
// independent of the answer, even for nested meeting decisions.
function invalidText(value: unknown, field = ""): string | undefined {
  if (typeof value === "string" && /[\0\uD800-\uDFFF]/u.test(value))
    return `${field} must contain valid Unicode without NUL characters.`;
  if (value && typeof value === "object") {
    for (const [name, child] of Object.entries(value)) {
      const note = invalidText(child, field ? `${field}.${name}` : name);
      if (note) return note;
    }
  }
}

export function validate(
  job: MemoryJob | "personal" | "file",
  request: RequestData,
  text: string,
) {
  let raw: Record<string, unknown> | null;
  try {
    raw = decode(text);
  } catch {
    return "Answer must be one valid JSON object.";
  }
  if (job === "personal") {
    const parsed = extractionResultSchema.safeParse(raw);
    if (!parsed.success) return issueNote(parsed.error.issues[0]);
    return (
      invalidText(parsed.data) ?? {
        kind: "personal" as const,
        value: parsed.data,
      }
    );
  }
  if (job === "file") {
    const parsed = filingOutput.safeParse(raw);
    if (!parsed.success) return issueNote(parsed.error.issues[0]);
    return (
      invalidText(parsed.data) ?? { kind: "file" as const, value: parsed.data }
    );
  }
  if (typeof raw?.reason === "string") raw.reason = shortenReason(raw.reason);
  const data = JSON.parse(request.data);
  if (
    job !== "fact_check" &&
    typeof raw?.standMd === "string" &&
    Array.from(raw.standMd.trim()).length > data.standMaxChars
  )
    return `standMd must have at most ${data.standMaxChars} characters. Rewrite it more concisely.`;
  const parsed = output[job].safeParse(raw);
  if (!parsed.success) return issueNote(parsed.error.issues[0]);
  const value = parsed.data;
  const note = invalidText(value);
  if (note) return note;
  if (job === "stand_refresh") {
    const { standSources } = value as MemoryJobOutput["stand_refresh"];
    const { entries } = data as MemoryJobInput["stand_refresh"];
    if (standSources.some((id) => !entries.some((e) => e.id === id)))
      return "standSources must contain only ids from entries.";
  }
  if ("ref" in value) {
    const source = (data as MemoryJobInput["fact_check"]).sources.find(
      (s) => s.ref === value.ref,
    );
    if (value.ref !== null && !source)
      return "ref must match a supplied source ref.";
    if (value.quote !== null && !source?.content.includes(value.quote))
      return "quote must be copied exactly from the content of the source named by ref.";
    if (value.verdict === "corrected") {
      if (!value.quote) return "quote and ref are required for a correction.";
      if (!value.passage || !data.standMd?.includes(value.passage))
        return "passage must be copied exactly from standMd for a correction.";
    }
  }
  return { kind: "wiki" as const, value };
}
