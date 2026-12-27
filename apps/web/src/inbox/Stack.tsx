import { useQueryClient } from "@tanstack/react-query";
import { waitingCount } from "@zack/core/inbox-cards";
import {
  type ComponentProps,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useLanguage, useT } from "../i18n";
import { pass, useShortcut } from "../keyboard/registry";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { usePushDevices } from "../settings/push-device";
import { openSettingsAt } from "../settings/settings-place";
import { playSound } from "../settings/sound";
import { shellQueries, useMe } from "../shell/data";
import { useTaskActions } from "../tasks/actions";
import { PickerCommand } from "../tasks/pickers";
import { taskAddress } from "../tasks/task-link";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { Kbd } from "../ui/Kbd";
import { useReducedMotion } from "../ui/metal-budget";
import { StateRing } from "../ui/StateRing";
import { toast, undoToast, undoVisibleToast } from "../ui/Toast";
import { CardFrame } from "./CardFrame";
import type { Card, CardEnv, CardOption, CardReply } from "./contract";
import { List } from "./List";
import type { InboxItem } from "./model";
import { keepOf, Noted } from "./Noted";
import { pile, rearrange, type Session, waitingBehind } from "./order";
import { onRelease, publishTop, settleWanted, useWanted } from "./pile-control";
import { useAllCards } from "./registry";
import { useInboxCache } from "./resolve";
import { SnoozeMenu, snoozeLabel } from "./Snooze";
import { type Leave, StackCard, type StampLabel } from "./StackCard";
import type { Swipe, Velocity } from "./useInboxSwipe";

/** Cards drawn: the top one and two hinted behind it. */
const VISIBLE = 3;
/** How fast a card leaves when a key, not a hand, sends it (px/s). */
const KEY_SPEED = 1800;

type Step = {
  card: Card;
  /** When it was made, to tell what `Z` means among other actions. */
  at: number;
  undoable: boolean;
  /** Names exactly the writes this decision made, so Z undoes those and no others. */
  tag: object;
  /** Settles when the write has: true if it went through. */
  settled: Promise<boolean>;
  /** Only some rows of a card that stays: undo does not move the card. */
  part?: boolean;
  /**
   * Takes the write back itself instead of through the task history (a
   * snooze wakes the card); true when it did.
   */
  revert?: () => Promise<boolean>;
  /** The toast that offers this step's undo, closed once it is undone. */
  toastId?: string | number;
  reverted?: boolean;
};
type View = "stack" | "list";
type Armed = { key: string; label: string };

const viewKey = (id: string) => `zack:inbox-view:${id}`;
function readView(id: string): View {
  try {
    return localStorage.getItem(viewKey(id)) === "list" ? "list" : "stack";
  } catch {
    return "stack";
  }
}

type Carried = {
  opened: string | null;
  session: Session | null;
  detail: string | null;
};
/** The pile on screen. Its successor in the other design is drawn before it leaves. */
let onScreen: (Carried & { owner: object }) | null = null;

/**
 * The Inbox: a pile of cards, one on top. Right takes the affirmative or
 * recommended option, left the negative or "not now" one; the same by finger
 * (the card follows it, a label fades in on the side it is pulled to), by the
 * arrow keys and, for the exact option, by 1 to 4. ↓ moves on (the card goes
 * to the back), ↑ goes back, Z undoes, R answers in your own words, Enter
 * opens the details. A decision takes effect at once; the card that leaves
 * is drawn on its own, so the next key already acts on the next card. The
 * list view shows the same cards, one line each.
 */
export function Stack({
  items,
  focus,
  beside = false,
  expanded = false,
  numbers = true,
  page = false,
}: {
  items: InboxItem[];
  focus?: string;
  /** The linked card starts with its details open: a link from outside. */
  expanded?: boolean;
  /** 1 to 4 choose an answer; not where the page uses them for its tabs. */
  numbers?: boolean;
  /**
   * On a page of its own (Classic's Inbox): the way to the list above, the
   * card as tall as it needs, the pile's controls and the notes below it.
   * Otherwise it fills a column and the card carries all of that.
   */
  page?: boolean;
  /** A task list on the same page owns ↑ and ↓ (and J, K). */
  beside?: boolean;
}) {
  const t = useT();
  const language = useLanguage();
  const reduced = useReducedMotion();
  const actions = useTaskActions();
  const cache = useInboxCache();
  const me = useMe();
  const client = useQueryClient();

  // The other design draws the pile elsewhere: it goes on where it was.
  const [carried] = useState<Carried | null>(() => onScreen);
  const owner = useRef({}).current;
  const [view, setViewState] = useState<View>(() =>
    carried ? readView(me.id) : "stack",
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: the view is read once per person
  useEffect(() => {
    const next = readView(me.id);
    setViewState(next);
    // In the list, the card a link opened or a task brought up is open, not
    // one line among many.
    const asked = focus ?? brought?.request;
    if (next === "list" && asked) setOpened(`request:${asked}`);
  }, [me.id]);
  const setView = (next: View) => {
    setViewState(next);
    setOpened(null);
    try {
      localStorage.setItem(viewKey(me.id), next);
    } catch {
      // The choice only lasts for this visit.
    }
  };

  const [picker, setPicker] = useState<{
    current?: string | null;
    done: (value: string | null | undefined) => void;
  } | null>(null);
  const pickAssignee = useCallback(
    (current?: string | null) =>
      new Promise<string | null | undefined>((done) =>
        setPicker({ current, done }),
      ),
    [],
  );
  const env: CardEnv = useMemo(
    () => ({ focus, pickAssignee }),
    [focus, pickAssignee],
  );

  const everything = useAllCards(items, env);
  // Blockers are the pile; records and notes sit under it and never block.
  // A card whose write is still in flight stays hidden, whatever a refetch says.
  const [pending, setPending] = useState<ReadonlySet<string>>(new Set());
  const pendingRef = useRef(pending);
  const setPendingKey = (key: string, on: boolean) => {
    const next = new Set(pendingRef.current);
    if (on) next.add(key);
    else next.delete(key);
    pendingRef.current = next;
    setPending(next);
  };
  const noted = everything.filter(
    (card) => card.group === "noted" && !pending.has(card.key),
  );
  // List view: which row is selected, and whether its card is open.
  const [selectedKey, setSelectedKey] = useState<string | undefined>();
  const [opened, setOpened] = useState<string | null>(carried?.opened ?? null);
  // The order of this Inbox session, set by the first cards shown and kept
  // after every refetch: cards that leave drop out, new ones join the end.
  const [session, setSession] = useState<Session | null>(
    carried?.session ?? null,
  );
  // A request link (`?r=`) brings its card to the top once, also a later one,
  // and the card open or selected follows it.
  const link = focus ? `request:${focus}` : undefined;
  const [linked, setLinked] = useState(link);
  const [promote, setPromote] = useState(link);
  // Detail is per card: a new top card starts closed, except the card a link
  // from outside opened, which starts expanded.
  const [detail, setDetail] = useState<string | null>(
    carried?.detail ?? (expanded && link ? link : null),
  );
  useEffect(() => {
    onScreen = { owner, opened, session, detail };
  });
  useEffect(
    () => () => {
      if (onScreen?.owner === owner) onScreen = null;
    },
    [owner],
  );
  const [notesOpen, setNotesOpen] = useState(false);
  const bring = (key: string) => {
    setSelectedKey(key);
    setPromote(key);
    // Never under the notes, never one line among many.
    setNotesOpen(false);
    if (opened || view === "list") setOpened(key);
  };
  // Asked for from the page: a task that waits for you, a desk, a visitor.
  const wanted = useWanted();
  const [brought, setBrought] = useState<typeof wanted>(null);
  if (wanted && wanted !== brought) {
    setBrought(wanted);
    bring(`request:${wanted.request}`);
  }
  useEffect(() => {
    if (brought) settleWanted(brought);
  }, [brought]);
  if (link !== linked) {
    setLinked(link);
    if (link) {
      bring(link);
      if (expanded) setDetail(link);
    } else {
      setPromote(undefined);
      if (linked && opened === linked) setOpened(null);
    }
  }
  // Cards in flight keep their place and arrival in the session, so a failed
  // write or an undo brings them back where they were.
  const placing = pile(
    session,
    everything.filter((card) => card.group !== "noted"),
    promote,
    pending,
  );
  if (placing.next) setSession(placing.next);
  if (placing.placed) setPromote(undefined);
  const queue = placing.queue.filter((card) => !pending.has(card.key));
  const queueRef = useRef(queue);
  queueRef.current = queue;
  /** Sets the order now: the next key press already sees it. */
  const keep = (next: Card[]) => {
    queueRef.current = next;
    arrange(next.map((card) => card.key));
  };
  /** The session's new order; cards in flight it does not name keep their slot. */
  const arrange = (keys: string[]) =>
    setSession((now) => ({
      keys: rearrange(now?.keys ?? [], keys, pendingRef.current),
      late: now?.late ?? [],
    }));
  /** Cards the person put back this sitting: the waiting line does not name them again. */
  const skipped = useRef(new Set<string>());

  const [leaving, setLeavingState] = useState<{ card: Card; leave: Leave }[]>(
    [],
  );
  /** The cards on their way out, known at once to the next key press. */
  const awayRef = useRef(new Set<string>());
  const setLeaving = (
    update: (
      entries: { card: Card; leave: Leave }[],
    ) => { card: Card; leave: Leave }[],
  ) =>
    setLeavingState((entries) => {
      const next = update(entries);
      awayRef.current = new Set(next.map((entry) => entry.card.key));
      return next;
    });
  const leave = (card: Card, dir: Swipe, velocity?: Velocity) => {
    const speed = velocity ?? {
      x: dir === "right" ? KEY_SPEED : -KEY_SPEED,
      y: 0,
    };
    awayRef.current = new Set(awayRef.current).add(card.key);
    setLeaving((l) => [
      ...l.filter((entry) => entry.card.key !== card.key),
      { card, leave: { dir, velocity: speed } },
    ]);
  };
  const history = useRef<Step[]>([]);

  const inList = view === "list" && !opened;
  const selectedCard =
    queue.find((card) => card.key === selectedKey) ?? queue[0];
  const openedCard = opened
    ? queue.find((card) => card.key === opened)
    : undefined;
  /** The card the person sees and acts on: never one that is leaving. */
  const current = () => {
    if (!inList && link && pendingRef.current.has(link)) return undefined;
    const live = queueRef.current.filter(
      (card) => !awayRef.current.has(card.key),
    );
    if (opened) return live.find((card) => card.key === opened);
    if (view === "stack") return live[0];
    return live.find((card) => card.key === selectedKey) ?? live[0];
  };

  const away = new Set(leaving.map((entry) => entry.card.key));
  // An open card whose write is in flight holds its place empty: the linked
  // request's settled card takes it, not the rest of the pile or "All done".
  const holding =
    (!!opened && pending.has(opened)) ||
    (!inList && !!link && pending.has(link));
  const shown = openedCard
    ? [openedCard]
    : holding
      ? []
      : queue.filter((card) => !away.has(card.key)).slice(0, VISIBLE);
  const head = shown[0];
  const active = view === "list" && !opened ? selectedCard : head;
  const readOnlyLink =
    !!active && active.key === linked && !active.items.length && !inList;
  // An agent waits on a card that arrived behind the pile: one quiet line
  // names it; nothing moves until the person asks (click or F).
  const behind = readOnlyLink
    ? undefined
    : waitingBehind(
        queue.filter((card) => !away.has(card.key)),
        session?.late ?? [],
        skipped.current,
        active?.key,
      );
  const forward = () => {
    if (!behind) return;
    keep([behind, ...queueRef.current.filter((c) => c.key !== behind.key)]);
    setSelectedKey(behind.key);
    setOpened(null);
  };

  // The room underlines the visitor whose card lies on top.
  const topKey = active?.key;
  useEffect(() => {
    publishTop(topKey?.startsWith("request:") ? topKey.slice(8) : null);
    return () => publishTop(null);
  }, [topKey]);

  const detailOpen = !!head && (!!head.unfolded || detail === head.key);
  const root = useRef<HTMLDivElement>(null);
  const replyEls = useRef(
    new Map<number, HTMLInputElement | HTMLButtonElement>(),
  );

  // Armed: an option that is hard to take back was swiped or keyed once.
  const [armed, setArmed] = useState<Armed | null>(null);
  const headKey = head?.key;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new top card disarms
  useEffect(() => setArmed(null), [headKey, view]);
  useEffect(() => {
    if (!armed) return;
    const timer = setTimeout(() => setArmed(null), 6000);
    return () => clearTimeout(timer);
  }, [armed]);

  // Focus never gets lost: when the card that held it is gone, the stack takes it.
  // biome-ignore lint/correctness/useExhaustiveDependencies: run when the top card changes
  useEffect(() => {
    const focused = document.activeElement;
    if (!focused || focused === document.body)
      root.current?.focus({ preventScroll: true });
  }, [headKey, view, opened]);

  const rollback = async (step: Step) => {
    history.current = history.current.filter((entry) => entry !== step);
    if (!step.revert) await actions.undoTag(step.tag);
    cache(step.card.items, "show");
  };

  const decide = (
    card: Card,
    option: Pick<CardOption, "undo" | "swipe" | "rows">,
    run: () => Promise<unknown>,
    velocity?: Velocity,
    revert?: Step["revert"],
  ): Step | undefined => {
    // One decision per card until its write has settled.
    if (pendingRef.current.has(card.key)) return;
    if (option.rows?.length && option.rows.length < card.items.length) {
      decidePart(card, option.rows, option.undo, run);
      return;
    }
    playSound("clear");
    if (option.swipe && !inList) leave(card, option.swipe, velocity);
    const rest = queueRef.current.filter((c) => c.key !== card.key);
    // If it ever comes back (undo, error), it comes back on top.
    arrange([card.key, ...rest.map((c) => c.key)]);
    queueRef.current = rest;
    const tag = {};
    setPendingKey(card.key, true);
    cache(card.items, "hide");
    setArmed(null);
    // The linked request stays open in the list, so its settled card
    // ("Already answered …") shows in place; any other card closes.
    const linkCard = card.key === link;
    if (!linkCard) setOpened(null);
    const write = actions.tagged(tag, run);
    const settled = write.then(
      () => true,
      () => false,
    );
    const step: Step = {
      card,
      at: performance.now(),
      undoable: option.undo !== "none",
      tag,
      settled,
      revert,
    };
    history.current.push(step);
    void write
      .catch(async () => {
        await rollback(step);
        setLeaving((l) => l.filter((entry) => entry.card.key !== card.key));
        // A failed write brings the question back closed, as before.
        if (linkCard) setOpened((key) => (key === card.key ? null : key));
      })
      // The card stays out until the server's own list has been read again;
      // for the linked request (`?r=`) also the requests it is drawn from, so
      // an answer turns it straight into its settled card, not the old
      // question or a loading card. A read of them that started during the
      // write may still carry the open request, so it is dropped first.
      .finally(() =>
        Promise.all([
          client.invalidateQueries({ queryKey: shellQueries.inbox.queryKey }),
          linkCard && focus
            ? client
                .cancelQueries({ queryKey: opKey("request.list") })
                .then(() =>
                  Promise.all([
                    client.invalidateQueries({
                      queryKey: opKey("request.list"),
                    }),
                    client.query(opQuery("request.list", { id: focus })),
                  ]),
                )
            : undefined,
        ])
          .catch(() => undefined)
          .finally(() => setPendingKey(card.key, false)),
      );
    return step;
  };

  /**
   * Some of a card's rows (a batch of drafts: take these, discard those): the
   * card stays with the rows left, only these are hidden, and Z takes back
   * exactly this write.
   */
  const decidePart = (
    card: Card,
    rows: InboxItem[],
    undo: CardOption["undo"],
    run: () => Promise<unknown>,
  ) => {
    const tag = {};
    playSound("clear");
    cache(rows, "hide");
    setArmed(null);
    const write = actions.tagged(tag, run);
    const settled = write.then(
      () => true,
      () => false,
    );
    const step: Step = {
      card: { ...card, items: rows },
      at: performance.now(),
      undoable: undo !== "none",
      tag,
      settled,
      part: true,
    };
    history.current.push(step);
    void write
      .catch(() => rollback(step))
      .finally(
        () =>
          void client.invalidateQueries({
            queryKey: shellQueries.inbox.queryKey,
          }),
      );
  };

  /** Chooses an option for a card; false when the card stays. */
  const choose = (card: Card, option: CardOption, velocity?: Velocity) => {
    if (option.disabled) return false;
    if (option.details) {
      setDetail(card.key);
      return false;
    }
    if (option.step) {
      void option.run();
      return false;
    }
    if (option.ask) {
      void option.ask().then((value) => {
        if (value !== undefined)
          decide(card, option, () => option.run(value), velocity);
      });
      return !!velocity && false;
    }
    decide(card, option, () => option.run(), velocity);
    return !(option.rows?.length && option.rows.length < card.items.length);
  };

  // The parcel in the team room: this card's own "Freigeben".
  const releaseRef = useRef<(request: string) => boolean>(() => false);
  releaseRef.current = (request) => {
    const card = queueRef.current.find(
      ({ key }) => key === `request:${request}`,
    );
    const option = card?.options.find(
      (entry) => entry.swipe === "right" && !entry.disabled,
    );
    if (!card || !option) return false;
    choose(card, option);
    return true;
  };
  useEffect(() => onRelease((request) => releaseRef.current(request)), []);

  const skip = (dir: Swipe, velocity?: Velocity, card = current()) => {
    if (!card || queueRef.current.length < 2) return false;
    if (!inList) leave(card, dir, velocity);
    skipped.current.add(card.key);
    keep([...queueRef.current.filter((c) => c.key !== card.key), card]);
    return !inList;
  };

  const directionOf = (card: Card, dir: Swipe, canSkip: boolean) =>
    readOnlyLink
      ? undefined
      : (card.options.find((entry) => entry.swipe === dir && !entry.disabled) ??
        (canSkip && dir === "left" && queueRef.current.length > 1
          ? "skip"
          : undefined));

  /** A list swipe can answer a decision, including one with a follow-up step. */
  const canSwipeRow = (card: Card) =>
    card.rowSwipe !== false &&
    !card.question &&
    !card.selection &&
    card.options.some(
      (option) =>
        option.swipe && !option.step && !option.details && !option.disabled,
    );

  /** A swipe or an arrow key: right is yes, left is no or not now. */
  const direct = (dir: Swipe, velocity?: Velocity, target?: Card) => {
    const rowSwipe = inList && !!target;
    const card = rowSwipe
      ? queueRef.current.find((entry) => entry.key === target.key)
      : current();
    if (!card || (target && target.key !== card.key)) return false;
    if (rowSwipe && !canSwipeRow(card)) return false;
    const option = directionOf(card, dir, view === "stack" || rowSwipe);
    if (!option) return false;
    if (option === "skip") return skip(dir, velocity, card);
    if (option.arm && armed?.key !== `${card.key}:${option.label}`) {
      setArmed({ key: `${card.key}:${option.label}`, label: option.label });
      return false;
    }
    if (rowSwipe && (option.step || option.details)) {
      setSelectedKey(card.key);
      setOpened(card.key);
    }
    return choose(card, option, velocity);
  };

  const reply = (card: Card, entry: CardReply, value: string) =>
    decide(card, { undo: entry.undo }, () => entry.run(value));

  const goBack = () => {
    if (readOnlyLink) return;
    if (view === "list" && !opened) {
      const index = queueRef.current.findIndex(
        (c) => c.key === selectedCard?.key,
      );
      setSelectedKey(queueRef.current[Math.max(0, index - 1)]?.key);
      return;
    }
    const card = current();
    if (card?.back?.()) return;
    if (!card) return;
    const live = queueRef.current.filter((c) => !awayRef.current.has(c.key));
    const last = live.at(-1);
    if (!last || live.length < 2 || opened) return;
    keep([last, ...queueRef.current.filter((c) => c.key !== last.key)]);
  };
  const goNext = () => {
    if (readOnlyLink) return;
    if (view === "list" && !opened) {
      const index = queueRef.current.findIndex(
        (c) => c.key === selectedCard?.key,
      );
      setSelectedKey(
        queueRef.current[Math.min(queueRef.current.length - 1, index + 1)]?.key,
      );
      return;
    }
    if (!opened) skip("left");
  };

  const undo = () => {
    if (readOnlyLink) return;
    // The newest visible offer wins, as everywhere else, before older steps.
    const elsewhere = () => {
      if (!undoVisibleToast()) actions.undo();
    };
    const last = history.current.at(-1);
    if (!last) return elsewhere();
    // A task finished in the list beside the pile after that decision.
    const newer = actions.newerThan(last.at, last.tag);
    if (newer) return void newer.then(elsewhere);
    const step = history.current.pop() ?? last;
    if (!step.undoable) {
      toast(t("webInbox.noUndo"));
      history.current = [];
      return;
    }
    revertStep(step);
  };

  /** Takes back one decision of this sitting, by Z or its toast. */
  const revertStep = (step: Step) => {
    if (step.reverted) return;
    step.reverted = true;
    history.current = history.current.filter((entry) => entry !== step);
    if (step.toastId !== undefined) toast.dismiss(step.toastId);
    // Exactly this card's own write, waited for if it is still on its way;
    // the card comes back only once the server has taken it back.
    void step.settled.then(async (written) => {
      if (!written) return;
      if (!(await (step.revert?.() ?? actions.undoTag(step.tag)))) {
        toast(t("webInbox.noUndo"));
        return;
      }
      // Some rows of a card that stayed: the card keeps its place.
      if (!step.part) {
        arrange([step.card.key, ...queueRef.current.map((c) => c.key)]);
        // A request is an open one again only once it has been read: on top then.
        setPromote(step.card.key);
      }
      cache(step.card.items, "show");
      if (step.revert) {
        toast(t("webTasks.undone"));
        void client.invalidateQueries({
          queryKey: shellQueries.inbox.queryKey,
        });
      }
    });
  };

  /**
   * Puts the card away until `until`: it leaves the pile at once and comes
   * back then, or earlier when something on it changes (a comment, a task
   * update, an unblock: the server wakes it). The toast and Z wake it now.
   */
  const [snoozeOpen, setSnoozeOpen] = useState(false);
  const snoozeKey = useRef<string | undefined>(undefined);
  const snoozable = (card: Card | undefined) =>
    !!card && card.items.length > 0 && !readOnlyLink;
  const openSnooze = () => {
    const card = current();
    if (!snoozable(card)) return false;
    snoozeKey.current = card?.key;
    setSnoozeOpen(true);
    return true;
  };
  const snooze = (until: Date) => {
    const card = queueRef.current.find((c) => c.key === snoozeKey.current);
    snoozeKey.current = undefined;
    if (!card || !snoozable(card)) return;
    const rowIds = card.items.map((row) => row.id);
    const set = (snoozeUntil: string | null) =>
      op("inbox.clear", {
        id: rowIds[0],
        ...(rowIds.length > 1 ? { ids: rowIds.slice(1) } : {}),
        snoozeUntil,
      });
    const step = decide(
      card,
      { undo: "history", swipe: "left" },
      () =>
        set(until.toISOString()).catch((error) => {
          if (step?.toastId !== undefined) toast.dismiss(step.toastId);
          playSound("error");
          toast.error(errorText(error, language));
          throw error;
        }),
      undefined,
      () =>
        set(null).then(
          () => true,
          (error) => {
            toast.error(errorText(error, language));
            return false;
          },
        ),
    );
    if (!step) return;
    step.toastId = undoToast(
      t("webInbox.snoozed", { when: snoozeLabel(language, until) }),
      () => revertStep(step),
    );
  };

  /** A row of the Notiert list: one click, optimistic, Z takes it back. */
  const takeNote = (card: Card, option: CardOption) =>
    decide(card, { undo: option.undo }, () => option.run());
  const keepAll = () => {
    // An agent's drafts are reviewed first; "alle" never reaches it blind.
    for (const card of noted.filter((entry) => !entry.batch)) {
      const option = keepOf(card);
      if (option) takeNote(card, option);
    }
  };

  const toggleDetail = (card: Card) => {
    if (card.unfolded) return;
    if (card.detail) setDetail((open) => (open === card.key ? null : card.key));
    else card.open?.();
  };

  // Under the open notes the card is out of sight: no key decides it.
  const inSight = { enabled: !notesOpen };
  useShortcut(
    "inbox.option",
    (event) => {
      if (event.repeat) return;
      const card = current();
      if (!card || (view === "list" && !opened)) return;
      const option = card.options[Number(event.key) - 1];
      if (option) choose(card, option);
    },
    { enabled: numbers && !notesOpen },
  );
  useShortcut(
    "inbox.decide",
    (event) => void direct(event.key === "ArrowRight" ? "right" : "left"),
    inSight,
  );
  useShortcut(
    "inbox.move",
    (event) =>
      event.key === "ArrowDown" || event.key === "j" ? goNext() : goBack(),
    inSight,
  );
  useShortcut("undo", undo);
  useShortcut("inbox.snooze", () => (openSnooze() ? undefined : pass), inSight);
  useShortcut("inbox.card", (event) => {
    if (notesOpen) return pass;
    const card = current();
    if (event.key === "r") {
      if (card?.replies?.length) {
        const field = replyEls.current.get(0);
        if (field instanceof HTMLButtonElement) field.click();
        else field?.focus();
      }
      return;
    }
    if (event.key === "o") {
      card?.open?.();
      return;
    }
    // F only while the line names a card; otherwise the key stays free.
    if (event.key === "f") {
      if (!behind) return pass;
      forward();
      return;
    }
    // Enter, D: details; in the list, open the row.
    if (inList) {
      if (selectedCard) setOpened(selectedCard.key);
      return;
    }
    if (!card) return;
    // On a question Enter is the recommended answer, like → (D opens details).
    if (
      event.key === "Enter" &&
      card.question &&
      card.options.some((option) => option.swipe === "right")
    )
      void direct("right");
    else toggleDetail(card);
  });
  useShortcut(
    "close",
    () => {
      if (opened) setOpened(null);
      else setDetail(null);
    },
    { enabled: !!opened || detailOpen },
  );

  // How many were decided in this sitting: the last one settles into "done".
  const most = useRef(0);
  most.current = Math.max(most.current, queue.length);
  const decided = Math.max(0, most.current - queue.length);

  const push = usePushDevices(true);
  // The badge counts the pile from the rows, as the rail, push and Slack do.
  const count = waitingCount(items);
  useEffect(() => {
    if (
      !push.current ||
      !push.list.data?.publicKey ||
      typeof Notification === "undefined" ||
      Notification.permission !== "granted"
    )
      return;
    void navigator.setAppBadge?.(count).catch(() => undefined);
  }, [push.current, push.list.data?.publicKey, count]);
  const canSetUpPush =
    push.support === "supported" &&
    typeof Notification !== "undefined" &&
    Notification.permission === "default" &&
    !!push.list.data?.publicKey &&
    push.local.isSuccess &&
    !push.current;

  const notedList = (
    <Noted
      page={page}
      cards={noted}
      open={notesOpen}
      onOpenChange={setNotesOpen}
      onChoose={takeNote}
      onKeepAll={keepAll}
    />
  );

  if (!head && !selectedCard && !leaving.length && !holding)
    return (
      <div data-inbox className="flex min-h-0 flex-col md:h-full">
        <div
          data-lens="clear"
          className={cx(
            "flex flex-1 flex-col justify-center gap-1.5 px-[22px] py-8",
            page
              ? "min-h-[50dvh] items-center text-center"
              : "glass-dense rounded-stack md:mb-2",
            // Cleared in this sitting: the last card's place settles into "done".
            decided > 0 && "rise-in",
          )}
        >
          <span className="mb-2">
            <StateRing state="done" size={36} />
          </span>
          <p className="text-[26px] leading-8 font-semibold tracking-[-0.024em] text-balance text-text">
            {t("desks.roomEmpty")}
          </p>
          <p className="text-text-2">{t("webInbox.emptyHint")}</p>
          {canSetUpPush && (
            <Button
              className={cx(
                "mt-3 pointer-coarse:min-h-11",
                !page && "self-start",
              )}
              onClick={() => openSettingsAt("notifications")}
            >
              {t("webInbox.setUpPush")}
            </Button>
          )}
        </div>
        {notedList}
      </div>
    );

  const labelOf = (
    card: Card,
    dir: Swipe,
    canSkip: boolean,
  ): StampLabel | null => {
    const option = directionOf(card, dir, canSkip);
    if (!option) return null;
    if (option === "skip")
      return { label: t("webInbox.next"), tone: "plain", skip: true };
    return {
      label: option.arm ? `${option.label} …` : option.label,
      tone:
        option.tone === "danger"
          ? "danger"
          : dir === "right"
            ? "primary"
            : "plain",
    };
  };

  const step =
    queue.length > 1 && !readOnlyLink && !page ? (
      <button
        type="button"
        onClick={() => setView("list")}
        title={t("desks.allWaiting")}
        className={cx(quiet, "-mr-2")}
      >
        {t("desks.step", {
          step: Math.max(1, queue.indexOf(head as Card) + 1),
          total: queue.length,
        })}
      </button>
    ) : undefined;
  const foot = (
    <div
      className={cx(
        "-mx-2 flex min-h-9 flex-wrap items-center justify-between gap-x-1 text-meta",
        page && "[&>button]:min-h-11",
      )}
    >
      {opened && view === "list" ? (
        <FooterButton
          label={t("webInbox.toList")}
          keys={["Esc"]}
          onClick={() => setOpened(null)}
        />
      ) : (
        <>
          {page && (
            <FooterButton
              label={t("webInbox.back")}
              keys={["↑"]}
              disabled={readOnlyLink || queue.length < 2}
              onClick={goBack}
            />
          )}
          <FooterButton
            label={t("webInbox.next")}
            keys={beside ? [] : ["↓"]}
            disabled={readOnlyLink || queue.length < 2}
            onClick={goNext}
          />
        </>
      )}
      <SnoozeMenu
        open={snoozeOpen}
        onOpenChange={(next) => {
          if (next) openSnooze();
          else setSnoozeOpen(false);
        }}
        onPick={snooze}
        trigger={
          <FooterButton
            label={t("webInbox.snooze")}
            keys={["H"]}
            disabled={!snoozable(active)}
          />
        }
      />
      {active?.open && !active.meta?.some((fact) => taskAddress(fact)) && (
        <FooterButton
          label={t("webInbox.open")}
          keys={["O"]}
          onClick={() => active.open?.()}
        />
      )}
      <FooterButton
        label={t("webInbox.undo")}
        keys={["Z"]}
        disabled={readOnlyLink}
        onClick={undo}
      />
    </div>
  );

  return (
    <div
      ref={root}
      data-inbox
      tabIndex={-1}
      className={cx(
        "flex w-full min-w-0 flex-col tabular-nums outline-none",
        !page && "md:h-full md:min-h-0",
      )}
    >
      {page && (
        <div className="segmented mb-4 self-start">
          {(["stack", "list"] as const).map((entry) => (
            <button
              key={entry}
              type="button"
              aria-pressed={view === entry}
              onClick={() => setView(entry)}
              className="segment touch-manipulation outline-none focus-visible:outline-solid"
            >
              {t(
                entry === "stack" ? "webInbox.viewStack" : "webInbox.viewList",
              )}
            </button>
          ))}
        </div>
      )}
      {/* The desk names the count; a screen reader hears each new one. */}
      <span role="status" className="sr-only">
        {t("inbox.waiting", { count })}
      </span>

      {behind && (
        <button
          type="button"
          onClick={forward}
          className="press mb-2 flex min-h-10 w-full shrink-0 items-center gap-2.5 rounded-control px-3 text-left text-meta text-text-2 outline-none hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-2 focus-visible:outline-strom pointer-coarse:min-h-11"
        >
          <span
            aria-hidden="true"
            className="size-1.5 shrink-0 rounded-full bg-glut"
          />
          <span className="min-w-0 flex-1 truncate">
            {t("inboxWaiting.line", {
              who: behind.waiting ?? "",
              title: behind.title,
            })}
          </span>
          <span className="flex shrink-0 items-center gap-1.5 font-medium">
            <Kbd keys={["F"]} />
            {t("inboxWaiting.forward")}
          </span>
        </button>
      )}

      {inList ? (
        <div
          data-lens="clear"
          className={cx(
            "flex min-h-0 flex-1 flex-col",
            !page && "glass-dense overflow-hidden rounded-stack md:mb-2",
          )}
        >
          {!page && (
            <div className="flex shrink-0 items-center gap-3 px-[22px] pt-4 pb-2 max-md:px-4">
              <h2 className="min-w-0 flex-1 truncate font-semibold text-text">
                {t("desks.allWaiting")}
              </h2>
              <button
                type="button"
                onClick={() => setView("stack")}
                className={quiet}
              >
                {t("webInbox.viewStack")}
              </button>
            </div>
          )}
          <div
            className={cx(
              !page && "no-scrollbar min-h-0 overflow-y-auto px-2 pb-3",
            )}
          >
            <List
              cards={queue}
              reduced={reduced}
              selected={selectedCard?.key}
              armed={armed}
              onSwipe={(card, dir, velocity) => direct(dir, velocity, card)}
              canSwipe={canSwipeRow}
              labelOf={(card, dir) => labelOf(card, dir, canSwipeRow(card))}
              onOpen={(key) => {
                setSelectedKey(key);
                setOpened(key);
              }}
            />
          </div>
        </div>
      ) : (
        // The top card fills its column; the two behind take the same size
        // and look out below it, so the pile reads as one stack.
        <div
          className={cx(
            "relative w-full",
            page
              ? "mb-11 min-h-[300px]"
              : "flex flex-col max-md:min-h-[calc(100dvh-172px-var(--dock)-var(--safe-top))] max-md:pb-4 md:min-h-0 md:flex-1 md:pb-[18px]",
          )}
        >
          {[
            ...leaving.map((entry) => ({
              card: entry.card,
              depth: 0,
              leave: entry.leave as Leave | null,
            })),
            ...shown.map((card, depth) => ({
              card,
              depth,
              leave: null as Leave | null,
            })),
          ].map(({ card, depth, leave }) => (
            <StackCard
              key={card.key}
              page={page}
              depth={depth}
              leave={leave}
              interactive={!leave && depth === 0}
              draft={!!card.draft}
              labels={{
                right: labelOf(card, "right", view === "stack"),
                left: labelOf(card, "left", view === "stack"),
              }}
              reduced={reduced}
              settling={leaving.length > 0}
              onSwipe={(dir, velocity) => direct(dir, velocity, card)}
              onTap={() => toggleDetail(card)}
              onGone={() =>
                setLeaving((l) => l.filter((entry) => entry.leave !== leave))
              }
            >
              <CardFrame
                page={page}
                card={card}
                active={!leave && depth === 0}
                detailOpen={depth === 0 && !leave && detailOpen}
                armed={
                  armed?.key.startsWith(`${card.key}:`)
                    ? armed.label
                    : undefined
                }
                onChoose={(option) => choose(card, option)}
                onReply={(entry, value) => reply(card, entry, value)}
                onToggleDetail={() => toggleDetail(card)}
                numbered={numbers}
                step={depth === 0 && !leave ? step : undefined}
                footer={depth === 0 && !leave && !page ? foot : undefined}
                replyRefs={(index) => (element) => {
                  if (element) replyEls.current.set(index, element);
                  else replyEls.current.delete(index);
                }}
              />
            </StackCard>
          ))}
        </div>
      )}
      {page && foot}

      <Dialog
        open={!!picker}
        onOpenChange={(open) => {
          if (!open && picker) {
            picker.done(undefined);
            setPicker(null);
          }
        }}
        title={t("webInbox.passOnTitle")}
        hideTitle
        animated={false}
        placement="top"
        className="w-[min(480px,calc(100vw-32px))] overflow-hidden max-sm:pb-[var(--safe-bottom)]"
      >
        {picker && (
          <PickerCommand
            kind="assignee"
            forward
            values={{ assignee: picker.current }}
            onSelect={(assignee) => {
              picker.done(assignee ?? null);
              setPicker(null);
            }}
          />
        )}
      </Dialog>

      {notedList}
    </div>
  );
}

/** Text that can be pressed, on glass. */
const quiet =
  "press touch-hit h-8 shrink-0 rounded-[10px] px-2 text-meta font-medium text-text-2 outline-none hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid";

function FooterButton({
  label,
  keys,
  ...rest
}: {
  label: string;
  keys: string[];
} & ComponentProps<"button">) {
  return (
    <button
      type="button"
      {...rest}
      className="press flex min-h-8 min-w-0 touch-manipulation items-center gap-1.5 rounded-[10px] px-2 font-medium whitespace-nowrap text-text-2 outline-none hover-fine:text-text focus-visible:outline-2 focus-visible:outline-strom disabled:opacity-45 pointer-coarse:min-h-11"
    >
      {/* Keys mean nothing under a thumb: the phone shows the words alone. */}
      <Kbd keys={keys} className="max-sm:hidden pointer-coarse:hidden" />
      <span>{label}</span>
    </button>
  );
}
