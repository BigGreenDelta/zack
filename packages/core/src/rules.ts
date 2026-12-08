export const agentCommentRule =
  "Agent comments and blockers: 500 characters, up to 4 bullets, at most one prose paragraph and three prose sentences. Skip greetings and closers.";
export const agentBodyRule =
  "Agent task bodies: 400 characters, up to 5 bullets, at most one prose paragraph and two prose sentences. Skip greetings and closers.";

export const writingRules = [
  "Lead with the action. Keep context after it.",
  "Agent task titles: 100 characters and no emoji.",
  agentBodyRule,
  agentCommentRule,
  "Wiki Stand: short pleasant German (<=1800 chars); dense technical details go in agentNotes (<=4000 chars).",
  "Cut chatbot greetings, closers, filler and decorative formatting. Keep titles emoji-free.",
  "State the cause and next step when blocked. Close work with one line of proof.",
  "File follow-ups as drafts. Check Zack memory (prime/search) before asking a human, and write back learnings with doc.remember + source.",
] as const;
