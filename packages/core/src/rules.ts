export const agentCommentRule =
  "Agent comments and blockers: what happened, why it matters and what comes next, readable for someone who missed your session. A few sentences usually do; the server stops at 1,500 characters.";
export const agentBodyRule =
  "Agent task bodies: why the task exists, what is needed and what comes next, readable without your session. Short labelled lines (Warum:, Was fehlt:, Nächster Schritt:) work well; the server stops at 800 characters.";

export const writingRules = [
  "Write for a person who has not seen your session: why this exists, what you need from them, what happens next. Name things by what they do, not by branch names or pull request numbers.",
  "Titles state the action in the reader's words, without emoji; they show in lists and notifications, so about 100 characters fit.",
  agentBodyRule,
  agentCommentRule,
  "A wiki Stand is what a person reads first: plain German with sources. Technical detail goes in agentNotes. The server stops at 1,800 and 4,000 characters.",
  "When blocked, say the cause and the next step. Close work with one line of proof (commit, URL or test result) so a reviewer can check it without asking.",
  "A task for yourself or another agent of your person is a record: close it yourself with proof; it expires after 7 days. Set confirmed only when your person asked for exactly this task, and only for yourself, your person or their other agents; a task for a colleague, a colleague's agent or the shared board always arrives as a draft they accept.",
  "For a choice, use request.ask linked to the task rather than a task that only asks for a yes. Keep working while it is open; prime shows the answer later.",
  "Suggest edits to human-written tasks in comments; the text stays theirs.",
  "Look in Zack before asking a person: prime with project, topic or task adds a brief, search finds the rest. Write what you learn back with doc.remember and its source, so nobody has to answer twice.",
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
