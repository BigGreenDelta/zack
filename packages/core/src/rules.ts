export const taskRule =
  "Finish work you can do now without creating a task. Create one only for explicit tracking, a handoff or a commitment that remains open. Reuse an existing task and close it with proof.";

export const questionRule =
  "Decide reversible details yourself. Ask only when a missing decision, permission or action genuinely blocks progress.";

/**
 * One runnable import of local notes, the form `zack doc import --input`
 * takes: the connect output, the CLI's refusal of another form and the
 * server's refusal of a wrong item all show it.
 */
export function docImportExample() {
  const input = JSON.stringify({
    label: "Lokale Notizen",
    items: [
      {
        doc: "<existing page slug>",
        text: "<one fact or preference>",
        source: "<notes file>",
      },
    ],
  });
  return `zack doc import --input '${input.replaceAll("'", "'\\''")}'`;
}

export const agentCommentRule =
  "Agent comments and blockers: what happened, why it matters and what comes next, readable for someone who missed your session. A few sentences usually do; the server stops at 1,500 characters.";
export const agentBodyRule =
  "Agent task bodies: why the task exists, what is needed and what comes next, readable without your session. Short labelled lines work well; the server stops at 800 characters.";

export const writingRules = [
  "Use the reader’s language. Write for someone who missed your session: why this exists, what you need from them, what happens next. Name things by what they do, not by branch names or pull request numbers.",
  "Titles state the action in the reader's words, without emoji; they show in lists and notifications, so about 100 characters fit.",
  agentBodyRule,
  agentCommentRule,
  "A wiki Stand is what a person reads first: plain language with sources. Technical detail goes in agentNotes. The server stops at 1,800 and 4,000 characters.",
  "When blocked, say the cause and the next step. Close work with one line of proof (commit, URL or test result) so a reviewer can check it without asking.",
  taskRule,
  "Record facts and decisions on their page with a source. Keep meeting notes and proposals there. Use confirmed for your person's agreed commitments. Work for others arrives as a draft.",
  questionRule,
  "Use request.ask for a necessary decision. Link the existing task if there is one. Keep working while it is open.",
  "Suggest edits to human-written tasks in comments; the text stays theirs.",
  "When a wiki page is wrong or incomplete and you do not know the right answer, or a search for something the team should know finds nothing, send one doc.report with where in Zack you looked. When you do know it, the next rule says when to record it.",
  "Look in Zack before asking a person: prime with project, topic or task adds a brief, search finds the rest. Record what you learned with doc.remember and its source only when your person asks or a Zack task needs it; otherwise offer it in one line.",
] as const;

/**
 * The one sentence every place that introduces Zack to an agent shares
 * (MCP server instructions, setup pages); the manual that prime returns
 * says the rest.
 */
export const zackLine =
  "Zack is this team's shared brain. Call prime first; it returns your manual.";

/**
 * The agent uses the person's current instruction, waits on filed requests,
 * and interacts with Zack through its tools, CLI or REST API.
 */
export const sessionRule =
  'Your person\'s instruction in this session approves that step, subject to the configured action policy. Wait on a filed request and show its url; never ask the person to type "done". Use Zack through these tools, the CLI or REST, never its web app.';

/**
 * The block an agent adds to its always-loaded instructions when Zack cannot
 * set up its harness itself. Fixed text, no secret, nothing from the
 * workspace: the words `zack connect` writes (packages/cli standing-block.ts),
 * without its markers and with no handle yet. The manual does the rest.
 */
export function standingBlock(
  origin: string,
  identity = "your person's agent",
) {
  return `## Zack, this team's shared brain

You are connected to Zack (${origin}) as ${identity}. Zack carries team decisions and open work between sessions.

- Look up people, projects and earlier decisions with \`zack search "<words>"\`.
- ${taskRule} ${questionRule} Use Zack for the request and keep working.
- The team reads what you write there. Record decisions, facts or anything from this computer (notes, memory files, other files) only when your person asks or the Zack task you work on needs it. Otherwise offer it in one line.
- Give helpers an existing task ref if available. Collect their findings once. Keep secrets out.

Use the Zack manual injected at session start, or run \`zack prime\` (\`zack.prime()\` in Code Mode).`;
}
