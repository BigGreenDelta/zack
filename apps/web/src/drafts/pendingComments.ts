type Send = { body: string; at: number };
export type Sending = { length: number; at: number }[];
type Comment = { author: string | null; body: string; createdAt: string };

// Keep the text only once. Each send owns a prefix of the remaining text.
// Later typing, even an identical reply, has no send marker.
export function replyWords(sends: Iterable<Send>, draft: string) {
  const parts: string[] = [];
  const sending: Sending = [];
  for (const { body, at } of sends) {
    parts.push(body);
    sending.push({ length: body.length, at });
  }
  if (draft) parts.push(draft);
  if (parts.length) return { base: "", mine: parts.join("\n\n"), sending };
}

export function unsent(
  mine: string,
  sending: Sending,
  author: string,
  comments: Comment[],
) {
  const own = comments
    .filter((comment) => comment.author === author)
    .sort((a, b) => Date.parse(a.createdAt) - Date.parse(b.createdAt));
  const remaining: string[] = [];
  let rest = mine;
  for (const { length, at } of sending) {
    if (!Number.isInteger(length) || length < 1 || length > rest.length)
      return mine;
    const body = rest.slice(0, length);
    if (length !== rest.length && !rest.startsWith("\n\n", length)) return mine;
    rest = rest.slice(length + 2);
    const index = own.findIndex(
      (comment) => comment.body === body && Date.parse(comment.createdAt) > at,
    );
    if (index < 0) remaining.push(body);
    else own.splice(index, 1);
  }
  if (rest) remaining.push(rest);
  return remaining.join("\n\n");
}
