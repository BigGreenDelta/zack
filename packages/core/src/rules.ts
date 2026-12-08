export const agentCommentRule =
  "Agent comments and blockers: up to five plain sentences or short labelled lines, 600 characters, up to 4 bullets. Proof lines stay one line. Skip greetings and closers.";
export const agentBodyRule =
  "Agent task bodies: up to five plain sentences or short labelled lines (Warum:, Was fehlt:, Nächster Schritt:), 600 characters, up to 5 bullets. Skip greetings and closers.";

export const writingRules = [
  "Write for a person who has not seen your session: why this exists (whose wish or which event), what you need from them, and what happens next.",
  "Name things by what they do, not by branch names, pull request numbers or internal labels.",
  "Agent task titles: the action, in the reader's words; 100 characters and no emoji.",
  agentBodyRule,
  agentCommentRule,
  "Cut chatbot greetings, closers, filler and decorative formatting.",
  "State the cause and next step when blocked. Close work with one line of proof.",
  "Note your own work freely: a task for yourself or another agent of your owner is a record. Close it yourself with task.status done and a line of proof; nobody confirms it, and it expires after 7 days if abandoned.",
  "A task for a person, another owner's agent or the shared board is a draft that asks for their time. Set confirmed only when your person asked for exactly this task in their own words.",
  "Need a choice from your person? Ask with request.ask (options, the recommended one, what each leads to), linked to the task. Never create a task only to get a yes or a pick between ways.",
  "After request.ask, start request.wait for its id in the background and keep working; prime shows the answer in your next session.",
  "Suggest edits to human-written tasks in comments.",
] as const;
