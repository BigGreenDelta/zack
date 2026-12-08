import type { ReactNode } from "react";
import type { InboxItem } from "./model";

/**
 * The card contract. Everything in the Inbox that needs a person's decision
 * is a `Card`; the stack (`Stack.tsx`) knows nothing about kinds beyond what
 * a card type returns here. Written up for other branches in
 * `docs/inbox-cards.md`.
 */

export type Tone = "primary" | "danger" | "plain";

/** What the stack lends to a card type while it builds its cards. */
export type CardEnv = {
  /** A request id from `/inbox?r=…`: that card is shown first, even if settled. */
  focus?: string;
  /** Asks who to hand a task to. Resolves `undefined` when cancelled. */
  pickAssignee: (current?: string | null) => Promise<string | null | undefined>;
};

export type CardOption = {
  /** Short German verb: "Freigeben", "Verwerfen". */
  label: string;
  /** What it does, in two or three words: "Erledigt", "7 Tage". */
  hint?: string;
  /** `primary` is the one chrome button; `danger` is glut. Default `plain`. */
  tone?: Tone;
  /**
   * One meaning per direction, the same for every card type. `right` is the
   * affirmative or recommended option (approve, confirm, the recommended
   * answer), `left` the negative or "not now" one (discard, give back,
   * backlog). Swipe and the arrow keys choose them; at most one option per
   * direction. A direction without an option moves the card to the back.
   * An option that cannot be undone (`undo: "none"`) is never swiped bare:
   * give it `arm`.
   */
  swipe?: "right" | "left";
  /**
   * A swipe or arrow key only arms this option (the card stays, the option
   * lights up and asks for a second tap or key); choosing it by its number or
   * a tap on it does it. For what is hard to take back.
   */
  arm?: boolean;
  /**
   * Asked before the card leaves (a picker, say). Resolve `undefined` to
   * cancel: nothing happens and the card stays. Otherwise the value goes to `run`.
   */
  ask?: () => Promise<unknown>;
  /**
   * Does it: one operation call, through `useTaskActions().run` so it is
   * optimistic-friendly, toasts its own error and can be undone with Z. The
   * stack has already hidden the card; throw to bring it back.
   */
  run: (value?: unknown) => Promise<unknown>;
  /** `none` when the server cannot take it back (a handoff decision). Z then says so. */
  undo?: "history" | "none";
  /**
   * Not a decision but a step inside the card (the first of two questions):
   * `run` only changes what the card shows. The card stays; nothing is hidden,
   * nothing is recorded for undo.
   */
  step?: boolean;
};

/** A free-text answer, reachable from the keyboard with R. */
export type CardReply = {
  label: string;
  placeholder: string;
  /** A password field; the text never enters a cache. */
  secret?: boolean;
  maxLength?: number;
  run: (text: string) => Promise<unknown>;
  undo?: "history" | "none";
};

export type Card = {
  /** Stable across renders and refetches: `task:12`, `request:<uuid>`. */
  key: string;
  /** The card type's id, for tests and the desktop contract. */
  type: string;
  /**
   * Order, coarse: 0 blocks someone else (an agent waiting, a colleague
   * waiting for an approval), 1 is due, 2 the rest. See `order.ts`.
   */
  tier: 0 | 1 | 2;
  /** Inside a tier, earlier first: a deadline or due date (ISO). Optional. */
  due?: string;
  /** Arrival (ISO); the last tie-break. */
  at: string;
  /** The small label top right: "Freigabe", "Frage an dich". */
  eyebrow: string;
  /** Gold chip for things that block; dashed edge for drafts. */
  chip?: "gold" | "draft";
  draft?: boolean;
  /** Who is asking. `null` for system cards (an expiring backlog task). */
  from?: { handle: string; kind: "human" | "agent" | null } | null;
  /** The headline: the one thing being decided, in one line. */
  title: string;
  /** Text under it, kept short; long text is cut with a fade. */
  body?: string;
  /** What is being asked, one line: "Als fertig gemeldet. Freigeben?" */
  ask?: string;
  askTone?: "danger";
  /** Exactly what is approved: shown in full, never cut. */
  facts?: { name: string; value: string }[];
  /** Subtitle pieces after the time: project name, "Fällig morgen", "Z-7". */
  meta?: string[];
  project?: string;
  /** Up to four. Keys 1 to 4 choose them, in this order. May be empty (read-only). */
  options: CardOption[];
  replies?: CardReply[];
  /** Opens in place with Enter; the card keeps its size. */
  detail?: ReactNode;
  /** Opens the thing itself (the task panel): O, or a tap on the header. */
  open?: () => void;
  /** Steps back inside the card (a multi-question card); ← calls it first. */
  back?: () => boolean;
  /** The inbox rows this card stands for; hidden at once when it is decided. */
  items: InboxItem[];
};

export type CardType = {
  id: string;
  /**
   * Which card this inbox row belongs to, or `null` when it is not yours.
   * Pure and cheap: the rail badge counts distinct keys without building cards.
   */
  groupKey: (item: InboxItem) => string | null;
  /**
   * Builds the cards of this type from the unread rows. A hook: use queries
   * for what the row does not carry. Return cards only when complete.
   */
  useCards: (items: InboxItem[], env: CardEnv) => Card[];
};

export const MAX_OPTIONS = 4;
