export type Stamp = { id: string; createdAt: string };
export type Comment = Stamp & { author: string | null; body: string };
type Marker = { after?: Stamp | null; confirmed?: string[] };
export type Send = Marker & { body: string };
export type Sending = (Marker & { length: number })[];

export function isStamp(value: unknown): value is Stamp {
  return (
    !!value &&
    typeof value === "object" &&
    "id" in value &&
    typeof value.id === "string" &&
    "createdAt" in value &&
    typeof value.createdAt === "string"
  );
}

// null means we saw the whole thread and had no earlier comment.
// Missing or truncated history without an own comment proves nothing.
export function newestOwn(
  comments: Comment[] | undefined,
  author: string,
  receipt?: Stamp,
  limit = Infinity,
) {
  let newest = receipt;
  for (const comment of comments ?? []) {
    if (comment.author !== author) continue;
    if (!newest || Date.parse(comment.createdAt) > Date.parse(newest.createdAt))
      newest = comment;
  }
  if (newest) return { id: newest.id, createdAt: newest.createdAt };
  return comments && comments.length < limit ? null : undefined;
}

// An overlapping equal reply may already have its own acknowledgement.
export function confirmed(sends: Iterable<Send>, body: string, id: string) {
  for (const send of sends)
    if (send.body === body) {
      send.confirmed ??= [];
      send.confirmed.push(id);
    }
}

// Keep the text only once. Each send owns a prefix of the remaining text.
// Later typing, even an identical reply, has no send marker.
export function replyWords(sends: Iterable<Send>, draft: string) {
  const parts: string[] = [];
  const sending: Sending = [];
  for (const { body, after, confirmed } of sends) {
    parts.push(body);
    sending.push({ length: body.length, after, confirmed });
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
  for (const { length, after, confirmed } of sending) {
    if (!Number.isInteger(length) || length < 1 || length > rest.length)
      return mine;
    const body = rest.slice(0, length);
    if (length !== rest.length && !rest.startsWith("\n\n", length)) return mine;
    rest = rest.slice(length + 2);
    const index = own.findIndex(
      (comment) =>
        comment.body === body &&
        !confirmed?.includes(comment.id) &&
        (after === null ||
          (after &&
            comment.id !== after.id &&
            Date.parse(comment.createdAt) > Date.parse(after.createdAt))),
    );
    if (index < 0) remaining.push(body);
    else own.splice(index, 1);
  }
  if (rest) remaining.push(rest);
  return remaining.join("\n\n");
}
