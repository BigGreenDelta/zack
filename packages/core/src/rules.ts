export const agentCommentRule =
  "Agent comments and blockers: 500 characters, up to 4 bullets, at most one prose paragraph and three prose sentences. Skip greetings and closers.";
export const agentBodyRule =
  "Agent task bodies: 400 characters, up to 5 bullets, at most one prose paragraph and two prose sentences. Skip greetings and closers.";

export const writingRules = [
  "Lead with the action. Keep context after it.",
  "Agent task titles: 100 characters and no emoji.",
  agentBodyRule,
  agentCommentRule,
  "A wiki Stand is what a person reads first: plain German with sources. Technical detail goes in agentNotes. The server stops at 1,800 and 4,000 characters.",
  "Cut chatbot greetings, closers, filler and decorative formatting. Keep titles emoji-free.",
  "State the cause and next step when blocked. Close work with one line of proof.",
  "File follow-ups as drafts. Suggest edits to human-written tasks in comments.",
  "Look in Zack before asking a person: prime with project, topic or task adds a brief, search finds the rest. Write what you learn back with doc.remember and its source, so nobody has to answer twice.",
] as const;
