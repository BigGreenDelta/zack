/**
 * Where an agent starts after connecting: a task (`Z-12`), an idea (`I-3`)
 * or `next`, the open work it is able to do. One link shape for all of them
 * (`/a/<start>`) and one resolver for the server's text and the CLI. Other
 * kinds (requests) plug in here with their prefix and operation.
 */
export type Start = {
  start: string;
  label: string;
  op: string;
  input: Record<string, unknown>;
  cli: string;
  mcp: string;
  /** The same call in Code Mode. */
  code: string;
};

export function parseStart(value: string | undefined | null): Start | null {
  const raw = value?.trim();
  if (!raw) return null;
  if (/^next$/i.test(raw))
    return {
      start: "next",
      label: "the next open task you can do",
      op: "task.next",
      input: {},
      cli: "zack next",
      code: "zack.task.next()",
      mcp: '`zack_task` with `{"action":"next"}`',
    };
  const task = /^(Z|[a-z][a-z0-9]{1,9})-(\d{1,10})$/i.exec(raw);
  const key = raw.toUpperCase();
  const id = task?.[1].toUpperCase() === "Z" ? Number(task[2]) : key;
  if (task)
    return {
      start: key,
      label: `task ${key}`,
      op: "task.get",
      input: { id },
      cli: `zack task get ${key}`,
      code: `zack.task.get({ id: ${JSON.stringify(id)} })`,
      mcp: `\`zack_task\` with \`{"action":"get","id":${JSON.stringify(id)}}\``,
    };
  const idea = /^I-(\d{1,9})$/i.exec(raw);
  if (idea)
    return {
      start: `I-${idea[1]}`,
      label: `idea I-${idea[1]}`,
      op: "idea.get",
      input: { id: Number(idea[1]) },
      cli: `zack idea get I-${idea[1]}`,
      code: `zack.idea.get({ id: ${idea[1]} })`,
      mcp: `\`zack_idea\` with \`{"action":"get","id":${idea[1]}}\``,
    };
  return null;
}
