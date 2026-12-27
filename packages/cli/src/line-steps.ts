export type Step = { name: string; text: string; said?: true };

function object(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

export function claudeText(row: unknown): string[] {
  if (!object(row) || row.type !== "assistant" || !object(row.message))
    return [];
  const parts = row.message.content;
  if (!Array.isArray(parts)) return [];
  const pieces: string[] = [];
  for (const part of parts)
    if (object(part) && part.type === "text" && typeof part.text === "string")
      pieces.push(part.text);
  return pieces;
}

function said(text: string): Step[] {
  const line = text.trim().split("\n", 1)[0].trim();
  return line ? [{ name: "", text: line.slice(0, 120), said: true }] : [];
}

export function claudeSteps(row: unknown): Step[] {
  return claudeText(row).flatMap(said);
}

export function codexSteps(row: unknown): Step[] {
  if (!object(row) || row.type !== "item.completed" || !object(row.item))
    return [];
  const item = row.item;
  return item.type === "agent_message" && typeof item.text === "string"
    ? said(item.text)
    : [];
}
