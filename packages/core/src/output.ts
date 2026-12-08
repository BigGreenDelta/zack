type RecordValue = Record<string, unknown>;
const isRecord = (value: unknown): value is RecordValue =>
  value !== null && typeof value === "object" && !Array.isArray(value);

function clip(text: string, limit: number) {
  return text.length > limit ? `${text.slice(0, limit)}…` : text;
}
function render(value: unknown, compact: boolean, depth = 0): string {
  if (value === null || value === undefined) return "None";
  if (Array.isArray(value)) {
    if (!value.length) return "None";
    const count = compact ? 8 : value.length;
    return [
      ...value
        .slice(0, count)
        .map((item) => `- ${render(item, compact, depth + 1)}`),
      ...(value.length > count ? [`… ${value.length - count} more`] : []),
    ].join("\n");
  }
  if (!isRecord(value)) return clip(String(value), compact ? 360 : 100_000);
  if (depth && typeof value.num === "number")
    return `${"stage" in value ? "I" : "Z"}-${value.num} [${value.stage ?? value.status ?? ""}] ${value.title ?? ""}${value.project ? ` · ${value.project}` : ""}${value.assignee ? ` · @${value.assignee}` : ""}${value.blocker ? ` · blocked: ${value.blocker}` : ""}`;
  if (
    depth &&
    typeof value.id === "string" &&
    typeof value.title === "string" &&
    typeof value.state === "string" &&
    typeof value.threshold === "string"
  )
    return `${value.id} [${value.state}] ${value.title}${value.dueOn ? ` · due ${value.dueOn}` : ""} · threshold: ${value.threshold}${value.url ? ` · ${value.url}` : ""}`;
  if (
    depth &&
    ("slug" in value || "id" in value) &&
    ("title" in value || "name" in value)
  )
    return `${value.slug ?? value.id} · ${value.title ?? value.name}`;
  if (depth > 4) return clip(JSON.stringify(value), 360);
  return (
    Object.entries(value)
      .filter(
        ([key, item]) =>
          item != null && (!compact || !key.endsWith("Id") || key === "fileId"),
      )
      .map(([key, item]) => {
        const text = render(item, compact, depth + 1);
        return `${key}: ${text.includes("\n") ? "\n" : ""}${text}`;
      })
      .join("\n") || "No fields"
  );
}

export function formatResult(
  name: string,
  data: unknown,
  { compact = false } = {},
) {
  if (isRecord(data)) {
    if (name === "docs.get" && typeof data.markdown === "string")
      return data.markdown;
    if (name === "doc.get" && typeof data.bodyMd === "string")
      return `${data.title} (${data.slug})\nProject: ${data.project ?? "none"}\n\n${data.bodyMd}`;
    if (
      (name === "task.get" || name === "task.block") &&
      typeof data.num === "number"
    ) {
      const heading = `Z-${data.num} [${data.status}] ${data.title}`;
      if (name === "task.block")
        return `${heading}\nBlocker: ${data.blocker}\nStatus remains ${data.status}.`;
      return [
        heading,
        `Assignee: ${data.assignee ?? "unassigned"}\nProject: ${data.project ?? "none"}\nBlocker: ${data.blocker ?? "none"}`,
        typeof data.body === "string" ? `\n${data.body}` : "",
        `\nLatest comments:\n${render(data.comments, compact)}`,
      ]
        .filter(Boolean)
        .join("\n");
    }
    if (name === "idea.get" && typeof data.num === "number") {
      const idea = `I-${data.num} [${data.stage}] ${data.title}${data.draft ? " (draft)" : ""}`;
      const {
        num: _,
        title: _title,
        stage: _stage,
        draft: _draft,
        creatorId: _creatorId,
        ownerId: _ownerId,
        assumptions,
        experiments,
        evidence,
        comments,
        suggestedNextStep,
        ...rest
      } = data;
      const text = render(
        {
          summary: data.summary,
          owner: data.owner,
          suggestedNextStep,
          assumptions,
          experiments: Array.isArray(experiments)
            ? experiments.map((item) => {
                const exp = item as RecordValue;
                return {
                  experiment: exp.title,
                  id: exp.id,
                  state: exp.state,
                  hypothesis: exp.hypothesis,
                  threshold: exp.threshold,
                  dueOn: exp.dueOn,
                  result: exp.result,
                  outcome: exp.outcome,
                  learning: exp.learning,
                };
              })
            : experiments,
          evidence,
          comments,
          ...rest,
        },
        compact,
      );
      return `${idea}\n${compact ? clip(text, 4800) : text}`;
    }
    if (name === "prime") {
      const actor = isRecord(data.actor) ? data.actor : {};
      const { actor: _, skill, ...rest } = data;
      return `@${actor.handle} (${actor.kind})\n${render(rest, compact)}${isRecord(skill) ? `\nSkill: zack docs get ${skill.name} or zack_docs get ${skill.name} (${skill.path})` : ""}`;
    }
  }
  const text = render(data, compact);
  return compact ? clip(text, 3600) : text;
}
