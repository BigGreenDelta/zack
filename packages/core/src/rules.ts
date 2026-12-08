export const agentCommentRule =
  "Agent comments and blockers: 500 characters, up to 4 bullets, at most one prose paragraph and two sentences per prose line. Skip greetings and closers.";
export const agentBodyRule =
  "Agent task bodies: 400 characters, up to 5 bullets, at most one prose paragraph and two sentences per prose line. Skip greetings and closers.";

export const writingRules = [
  "Lead with the action. Keep context after it.",
  "Agent task titles: 100 characters and no emoji.",
  agentBodyRule,
  agentCommentRule,
  "Cut chatbot greetings, closers, filler and decorative formatting. Keep titles emoji-free.",
  "State the cause and next step when blocked. Close work with one line of proof.",
  "File follow-ups as drafts. Suggest edits to human-written tasks in comments.",
] as const;
