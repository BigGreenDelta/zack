// [person, agent]. A person's text is never rejected for its length: the
// interface may hint, the server does not refuse. An agent's cap only stops
// dumps; what good text is lives in the writing rules prime returns. The web
// forms read the same table, so a form is never stricter than the server.
export const textLimits = {
  title: [Infinity, 120],
  body: [Infinity, 800],
  comment: [Infinity, 1500],
  timelineTitle: [Infinity, 120],
  timelineBody: [Infinity, 400],
  status: [Infinity, 600],
  doc: [Infinity, 8000],
  docTitle: [Infinity, Infinity],
  ideaTitle: [140, 140],
  ideaShort: [600, 600],
  ideaNotes: [Infinity, 8000],
  declineReason: [Infinity, 200],
} as const;

export type TextField = keyof typeof textLimits;

/** The most characters the server takes in `field` from this kind of actor. */
export function textLimit(field: TextField, kind: "human" | "agent") {
  return textLimits[field][kind === "agent" ? 1 : 0];
}
