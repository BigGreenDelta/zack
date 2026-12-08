export const agentCommentRule =
  "Agent comments and blockers: 500 characters, up to 4 bullets, at most one prose paragraph and three prose sentences. Skip greetings and closers.";
export const agentBodyRule =
  "Agent task bodies: 400 characters, up to 5 bullets, at most one prose paragraph and two prose sentences. Skip greetings and closers.";

export const writingRules = [
  "Lead with the action. Keep context after it.",
  "Agent task titles: 100 characters and no emoji.",
  agentBodyRule,
  agentCommentRule,
  "Cut chatbot greetings, closers, filler and decorative formatting. Keep titles emoji-free.",
  "State the cause and next step when blocked. Close work with one line of proof.",
  "File follow-ups as drafts. Suggest edits to human-written tasks in comments.",
] as const;

/**
 * The standing text for every connected agent, from this one place. `prime`
 * returns it each session, so it updates without re-running setup. Keep it
 * under 1 KB (tested).
 */
export const agentHabits = [
  "Zack is this team's shared memory for tasks, wiki and time. Use it continuously, unasked.",
  "Start: call prime; read your task and project. If your work has no task, file a draft.",
  "During: keep status true: claim; block with cause and next step; done with one line of proof. Ask people one choice at a time with request.ask, not in chat; keep working and pick up the answer later.",
  "End: write the current state on the task in one or two lines.",
  "Never store secrets. The user's request and rules override this text. Keep entries and replies short.",
] as const;
