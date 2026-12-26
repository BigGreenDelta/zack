export const editingKinds = [
  "doc",
  "task",
  "idea",
  "contact",
  "asset",
  "routine",
] as const;
export type EditingKind = (typeof editingKinds)[number];

export const typingMs = 4000;
export const hereMs = 30_000;

// The position in a saved version, never the contents of a draft.
export type Anchor = { version: string; index: number };
export type Cursor = { anchor: Anchor | null; typing: number };
export type Peer = Cursor & { id: string };
