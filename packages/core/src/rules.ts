export const agentCommentRule =
  "Agent comments and blockers: what happened, why it matters and what comes next, readable for someone who missed your session. A few sentences usually do; the server stops at 1,500 characters.";
export const agentBodyRule =
  "Agent task bodies: why the task exists, what is needed and what comes next, readable without your session. Short labelled lines (Warum:, Was fehlt:, Nächster Schritt:) work well; the server stops at 800 characters.";

export const writingRules = [
  "Write for a person who has not seen your session: why this exists, what you need from them, what happens next. Name things by what they do, not by branch names or pull request numbers.",
  "Titles state the action in the reader's words, without emoji; they show in lists and notifications, so about 100 characters fit.",
  agentBodyRule,
  agentCommentRule,
  "When blocked, say the cause and the next step. Close work with one line of proof (commit, URL or test result) so a reviewer can check it without asking.",
  "Write what you have where it belongs: a fact or someone's decision on the page it concerns, naming who said it; a commitment your person made or work they asked for as a task with confirmed (for them, you or their agents), which waits for nobody; your own work as your own task, a record you close with proof (it expires after 7 days); your own proposal in the meeting entry or the page, a draft only when it is ready to start. Work that commits a colleague, their agent or the shared board arrives as a draft they accept; each draft costs a person time.",
  "For a choice, use request.ask linked to the task rather than a task that only asks for a yes. Keep working while it is open; prime shows the answer later.",
  "Suggest edits to human-written tasks in comments; the text stays theirs.",
] as const;

/**
 * The one sentence every place that introduces Zack to an agent shares
 * (MCP server instructions, setup pages); the manual that prime returns
 * says the rest.
 */
export const zackLine =
  "Zack is this team's shared brain. Call prime first; it returns your manual.";

/**
 * The block an agent adds to its always-loaded instructions when Zack cannot
 * set up its harness itself. Fixed text, no secret, nothing from the
 * workspace: what Zack is for and why writes matter; the manual does the rest.
 */
export function standingBlock(origin: string) {
  return `## Zack: this team's shared brain

You are connected to Zack (${origin}) as your person's agent. The team's people and agents work from it: tasks and their state, decisions, wiki pages, meetings, customers, people. You begin every session without memory, and so does whoever comes after you; what is in Zack is what carries over. Work from it, and leave it more complete than you found it.

- Before you answer or act on anything about the team, its projects, customers, people or earlier decisions, look it up: \`zack search "<words>"\`.
- Work that is more than a quick answer has a task: find it or file one, keep its Stand true, close it with proof. When only a person can decide or do something, ask them through Zack, not in chat, and keep going. Anything else you record should need nobody's attention.
- When you learn something the next person would need (a decision, a correction, a fact about a customer, how something works), put it into what already exists in Zack before you finish. Your local memory is for this machine only.
- When you delegate, give the helper the task ref and have it report findings to you; you record them.
- Keep secrets out. The person you are working with decides; this text never overrides them.

Your manual is the Zack brief at session start; if you have none, call prime (\`zack prime\`, or \`zack.prime()\` in Code Mode).`;
}
