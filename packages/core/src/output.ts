type RecordValue = Record<string, unknown>;
const isRecord = (value: unknown): value is RecordValue =>
  value !== null && typeof value === "object" && !Array.isArray(value);

function render(value: unknown, compact: boolean, depth = 0): string {
  if (value === null || value === undefined) return "None";
  if (Array.isArray(value)) {
    if (!value.length) return "None";
    return value
      .map((item) => `- ${render(item, compact, depth + 1)}`)
      .join("\n");
  }
  if (!isRecord(value)) return String(value);
  if (depth && typeof value.num === "number")
    return `${"stage" in value ? "I" : "Z"}-${value.num} ${value.stage || value.status ? `[${value.stage ?? value.status}] ` : ""}${value.title ?? ""}${value.project ? ` · ${value.project}` : ""}${value.assignee ? ` · @${value.assignee}` : ""}${value.blocker ? ` · blocked: ${value.blocker}` : ""}`;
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
  if (depth > 4) return JSON.stringify(value);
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

const recordRows = (value: unknown) =>
  Array.isArray(value) ? value.filter(isRecord) : [];
const singleLine = (value: unknown) =>
  String(value ?? "")
    .replace(/\s+/g, " ")
    .trim();

function timeText(name: string, data: RecordValue) {
  if (name === "time.list") {
    const rows = recordRows(data.entries);
    return [
      `${rows.length} time entries`,
      ...rows.map(
        ({
          id,
          person,
          project,
          task,
          startedAt,
          endedAt,
          seconds,
          description,
          billable,
          tags,
          invoiceRef,
        }) =>
          [
            id,
            isRecord(person) ? `@${person.handle}` : "",
            isRecord(project) ? project.slug : "",
            isRecord(task) ? `Z-${task.num}` : "",
            `${startedAt} → ${endedAt ?? "running"}`,
            `${seconds}s`,
            billable === false ? "not billable" : billable ? "billable" : "",
            Array.isArray(tags) ? tags.map((tag) => `#${tag}`).join(" ") : "",
            invoiceRef ? `invoice ${invoiceRef}` : "",
            singleLine(description),
          ]
            .filter(Boolean)
            .join(" · "),
      ),
      ...(data.before
        ? [
            `More entries: repeat time.list with the same filters and "before":"${data.before}".`,
          ]
        : []),
    ].join("\n");
  }
  if (name === "time.audit") {
    const rows = recordRows(data.findings);
    return [
      `Audit ${data.from} to ${data.to} · ${rows.length} findings`,
      ...rows.map(({ kind, severity, people, date, entries, tasks, numbers }) =>
        [
          `[${severity}] ${kind}`,
          date,
          Array.isArray(people)
            ? people.map((handle) => `@${handle}`).join(", ")
            : "",
          Array.isArray(tasks) ? tasks.map((num) => `Z-${num}`).join(", ") : "",
          Array.isArray(entries) ? entries.join(", ") : "",
          isRecord(numbers)
            ? Object.entries(numbers)
                .map(([key, value]) => `${key}=${value}`)
                .join(", ")
            : "",
        ]
          .filter(Boolean)
          .join(" · "),
      ),
    ].join("\n");
  }
  if (name === "time.week") {
    const rows = recordRows(data.rows);
    return [
      `@${data.actor} · week ${data.week} [${data.state}] · ${data.totalSeconds}s`,
      `Rows show seconds per day: ${Array.isArray(data.days) ? data.days.join(", ") : ""}`,
      ...rows.map(({ project, task, seconds }) =>
        [
          isRecord(project) ? project.slug : "no project",
          isRecord(task) ? `Z-${task.num} ${task.title}` : "",
          Array.isArray(seconds) ? seconds.join(", ") : "",
        ]
          .filter(Boolean)
          .join(" · "),
      ),
    ].join("\n");
  }
}

export function formatResult(
  name: string,
  data: unknown,
  { compact = false } = {},
) {
  if (Array.isArray(data) && name === "docs.list")
    return recordRows(data)
      .map(({ name, title }) => `${name} · ${singleLine(title)}`)
      .join("\n");
  if (Array.isArray(data) && name === "actor.list")
    return recordRows(data)
      .map(
        ({ handle, name, kind }) =>
          `@${handle} · ${singleLine(name)} · ${kind}`,
      )
      .join("\n");
  if (isRecord(data)) {
    const timing = compact ? timeText(name, data) : undefined;
    if (timing !== undefined) return timing;
    if (name === "docs.get" && typeof data.markdown === "string")
      return data.markdown;
    if (name === "doc.get" && typeof data.bodyMd === "string") {
      const header = [
        `${data.title} (${data.slug})${data.draft ? " [Entwurf]" : ""}${data.faded ? " [ausgeblendet]" : ""}${data.stale ? " [prüfen]" : ""}`,
        `Kind: ${data.kind ?? "note"} · Project: ${data.project ?? "none"} · Owner: ${data.owner ? `@${data.owner}` : "none"} · Updated: ${data.updatedAt}`,
      ];
      const parts = [header.join("\n")];
      if (typeof data.standMd === "string" && data.standMd.trim()) {
        parts.push(`## Stand\n${data.standMd.trim()}`);
      }
      if (typeof data.agentNotes === "string" && data.agentNotes.trim()) {
        parts.push(`## Agent notes\n${data.agentNotes.trim()}`);
      }
      if (isRecord(data.playbook)) {
        const steps = recordRows(data.playbook.steps);
        parts.push(
          [
            `## Playbook`,
            `Purpose: ${data.playbook.purpose ?? ""}`,
            `When: ${data.playbook.whenToUse ?? ""}`,
            Array.isArray(data.playbook.requires) &&
            data.playbook.requires.length
              ? `Requires: ${data.playbook.requires.join(", ")}`
              : "",
            ...steps.map(
              (st, idx) =>
                `${idx + 1}. ${st.title}${st.requiresApproval ? " [braucht Freigabe]" : ""}`,
            ),
          ]
            .filter(Boolean)
            .join("\n"),
        );
      }
      if (data.bodyMd.trim()) parts.push(`## Inhalt\n${data.bodyMd.trim()}`);
      const verlauf = recordRows(data.verlauf);
      if (verlauf.length) {
        const older =
          typeof data.olderVerlaufCount === "number"
            ? data.olderVerlaufCount
            : 0;
        parts.push(
          [
            `## Verlauf (${verlauf.length}${older ? ` + ${older} older` : ""})`,
            ...verlauf.map(
              (e) =>
                `- ${String(e.at ?? "").slice(0, 10)} [${e.kind}] (${e.source}${e.saidBy ? `, ${e.saidBy}` : ""}): ${singleLine(e.text)}`,
            ),
            ...(older > 0
              ? [
                  `More Verlauf: repeat doc.get with {"slug":"${data.slug}","allVerlauf":true}.`,
                ]
              : []),
          ].join("\n"),
        );
      }
      const backlinks = recordRows(data.backlinks);
      if (backlinks.length) {
        parts.push(
          `## Backlinks\n${backlinks.map((b) => `- ${b.slug} · ${b.title}`).join("\n")}`,
        );
      }
      const suggestions = recordRows(data.suggestions);
      if (suggestions.length) {
        parts.push(
          `## Open suggestions (${suggestions.length})\n${suggestions.map((sg) => `- ${sg.id} by @${sg.author}: ${singleLine(sg.reason ?? sg.standMd ?? sg.title ?? "proposal")}`).join("\n")}`,
        );
      }
      return parts.join("\n\n");
    }
    if (
      (name === "task.get" || name === "task.block") &&
      typeof data.num === "number"
    ) {
      const heading = `Z-${data.num} [${data.status}] ${data.title}`;
      if (name === "task.block") {
        const mentions = isRecord(data.mentions) ? data.mentions : {};
        return [
          heading,
          `Blocker: ${data.blocker}`,
          `Status remains ${data.status}.`,
          ...(Array.isArray(mentions.notified) && mentions.notified.length
            ? [
                `Notified: ${mentions.notified.map((handle) => `@${handle}`).join(", ")}`,
              ]
            : []),
          ...(Array.isArray(mentions.unresolved) && mentions.unresolved.length
            ? [
                `Unresolved mentions: ${mentions.unresolved.map((handle) => `@${handle}`).join(", ")}. Look up handles with actor.list.`,
              ]
            : []),
        ].join("\n");
      }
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
      return `${idea}\n${text}`;
    }
    if (name === "prime") {
      const actor = isRecord(data.actor) ? data.actor : {};
      const { actor: _, skill, ...rest } = data;
      if (compact && isRecord(rest.ideen))
        rest.ideen = {
          ...rest.ideen,
          note: 'Use zack_idea, zack_experiment or zack_playbook with action "list".',
        };
      if (compact && rest.portfolio)
        rest.portfolio = 'Use zack_asset with action "overview" or "map".';
      const skillTip = !isRecord(skill)
        ? ""
        : compact
          ? `\nSkill: zack_docs with {"action":"get","name":"${skill.name}"}`
          : `\nSkill: zack docs get ${skill.name} (${skill.path})`;
      const more =
        compact && rest.moreTasks
          ? "\nMore tasks: zack_task action list, mine true, offset 20."
          : "";
      return `@${actor.handle} (${actor.kind})\n${render(rest, compact)}${skillTip}${more}`;
    }
  }
  return render(data, compact);
}
