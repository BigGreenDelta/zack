import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useShortcut } from "../keyboard/registry";
import type { ShortcutId } from "../keyboard/shortcuts";
import { ApiError } from "../lib/api";
import { usePushDevices } from "../settings/push-device";
import { openSettings } from "../settings/Settings";
import { shellQueries, useMe } from "../shell/data";
import { useTaskActions } from "../tasks/actions";
import { PickerCommand } from "../tasks/pickers";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { EmptyState } from "../ui/EmptyState";
import { Kbd } from "../ui/Kbd";
import { useReducedMotion } from "../ui/metal-budget";
import { StateRing } from "../ui/StateRing";
import { toast, undoVisibleToast } from "../ui/Toast";
import { CardFrame } from "./CardFrame";
import type { Card, CardEnv, CardOption, CardReply } from "./contract";
import { List } from "./List";
import type { InboxItem } from "./model";
import { Noted } from "./Noted";
import { reconcile } from "./order";
import { useAllCards } from "./registry";
import { useInboxCache } from "./resolve";
import { type Leave, StackCard, type Swipe, type Velocity } from "./StackCard";

const text = {
  empty: "Alles erledigt.",
  emptyHint:
    "Hier landen Fragen und Freigaben von Agents, neue Aufgaben für dich und Entwürfe. Eine Karte nach der anderen.",
  push: "Benachrichtigungen einrichten",
  back: "Zurück",
  next: "Weiter",
  undo: "Rückgängig",
  open: "Öffnen",
  noUndo: "Das lässt sich nicht zurücknehmen.",
  to: "Weitergeben",
  swipeNext: "Weiter",
  views: "Ansicht",
  stack: "Stapel",
  list: "Liste",
  toList: "Zur Liste",
  armed: "Nochmal, dann geschieht es",
};

/** Cards drawn: the top one and two hinted behind it. */
const VISIBLE = 3;
/** How fast a card leaves when a key, not a hand, sends it (px/s). */
const KEY_SPEED = 1800;

type Step = { card: Card; undoable: boolean };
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
}: {
  items: InboxItem[];
  focus?: string;
}) {
  const reduced = useReducedMotion();
  const actions = useTaskActions();
  const cache = useInboxCache();
  const me = useMe();
  const client = useQueryClient();

  const [view, setViewState] = useState<View>("stack");
  useEffect(() => setViewState(readView(me.id)), [me.id]);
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
  const all = everything.filter((card) => card.group !== "noted");
  const noted = everything.filter((card) => card.group === "noted");
  // The order a person is working in: new cards join the end.
  const [order, setOrder] = useState<string[]>(() =>
    focus ? [`request:${focus}`] : [],
  );
  const queue = reconcile(order, all);
  const queueRef = useRef(queue);
  queueRef.current = queue;
  /** Sets the order now: the next key press already sees it. */
  const keep = (next: Card[]) => {
    queueRef.current = next;
    setOrder(next.map((card) => card.key));
  };

  const [leaving, setLeaving] = useState<{ card: Card; leave: Leave }[]>([]);
  const history = useRef<Step[]>([]);

  // List view: which row is selected, and whether its card is open.
  const [selected, setSelected] = useState(0);
  const [opened, setOpened] = useState<string | null>(null);
  const inList = view === "list" && !opened;
  const selectedCard = queue[Math.min(selected, Math.max(0, queue.length - 1))];
  const openedCard = opened
    ? queue.find((card) => card.key === opened)
    : undefined;
  const current = () => {
    const live = queueRef.current;
    if (view === "stack") return live[0];
    if (opened) return live.find((card) => card.key === opened);
    return live[Math.min(selected, Math.max(0, live.length - 1))];
  };

  const away = new Set(leaving.map((entry) => entry.card.key));
  const shown = openedCard
    ? [openedCard]
    : queue.filter((card) => !away.has(card.key)).slice(0, VISIBLE);
  const head = shown[0];
  const active = view === "list" && !opened ? selectedCard : head;

  // Detail is per card: a new top card starts closed.
  const [detail, setDetail] = useState<string | null>(null);
  const detailOpen = !!head && detail === head.key;
  const root = useRef<HTMLDivElement>(null);
  const replyEls = useRef(new Map<number, HTMLInputElement>());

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

  const decide = (
    card: Card,
    option: Pick<CardOption, "undo" | "swipe">,
    run: () => Promise<unknown>,
    velocity?: Velocity,
  ) => {
    const dir = option.swipe;
    if (dir) {
      // A decision leaves in its own direction, by hand or by key.
      const speed = velocity ?? {
        x: dir === "right" ? KEY_SPEED : -KEY_SPEED,
        y: 0,
      };
      setLeaving((l) => [
        ...l.filter((entry) => entry.card.key !== card.key),
        { card, leave: { dir, velocity: speed } },
      ]);
    }
    const rest = queueRef.current.filter((c) => c.key !== card.key);
    // If it ever comes back (undo, error), it comes back on top.
    setOrder([card.key, ...rest.map((c) => c.key)]);
    queueRef.current = rest;
    const step: Step = { card, undoable: option.undo !== "none" };
    history.current.push(step);
    cache(card.items, "hide");
    setArmed(null);
    setOpened(null);
    void run().catch((error) => {
      history.current = history.current.filter((entry) => entry !== step);
      // Already decided elsewhere (a second window, an agent): it is gone, not back.
      if (error instanceof ApiError && error.code === "conflict") {
        void client.invalidateQueries({
          queryKey: shellQueries.inbox.queryKey,
        });
        return;
      }
      cache(card.items, "show");
      setLeaving((l) => l.filter((entry) => entry.card.key !== card.key));
    });
  };

  /** Chooses an option for a card; false when the card stays. */
  const choose = (card: Card, option: CardOption, velocity?: Velocity) => {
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
    return true;
  };

  const skip = (dir: Swipe, velocity?: Velocity) => {
    const card = queueRef.current[0];
    if (!card || queueRef.current.length < 2) return false;
    const speed = velocity ?? {
      x: dir === "right" ? KEY_SPEED : -KEY_SPEED,
      y: 0,
    };
    setLeaving((l) => [
      ...l.filter((entry) => entry.card.key !== card.key),
      { card, leave: { dir, velocity: speed } },
    ]);
    keep([...queueRef.current.slice(1), card]);
    return true;
  };

  /** A swipe or an arrow key: right is yes, left is no or not now. */
  const direct = (dir: Swipe, velocity?: Velocity) => {
    const card = current();
    if (!card) return false;
    const option = card.options.find((entry) => entry.swipe === dir);
    if (!option)
      return view === "stack" && dir === "left" ? skip(dir, velocity) : false;
    if (option.arm && armed?.key !== `${card.key}:${option.label}`) {
      setArmed({ key: `${card.key}:${option.label}`, label: option.label });
      return false;
    }
    return choose(card, option, velocity);
  };

  const reply = (card: Card, entry: CardReply, value: string) =>
    decide(card, { undo: entry.undo }, () => entry.run(value));

  const goBack = () => {
    if (view === "list" && !opened) {
      setSelected((index) => Math.max(0, index - 1));
      return;
    }
    const card = current();
    if (card?.back?.()) return;
    const last = queueRef.current.at(-1);
    if (!last || queueRef.current.length < 2 || opened) return;
    keep([last, ...queueRef.current.slice(0, -1)]);
  };
  const goNext = () => {
    if (view === "list" && !opened) {
      setSelected((index) => Math.min(queueRef.current.length - 1, index + 1));
      return;
    }
    if (!opened) skip("left");
  };

  const undo = () => {
    const step = history.current.pop();
    if (!step) {
      // Nothing decided in this sitting: the newest visible offer wins, as
      // everywhere else, before the older task steps.
      if (!undoVisibleToast()) actions.undo();
      return;
    }
    if (!step.undoable) {
      toast(text.noUndo);
      history.current = [];
      return;
    }
    setOrder([step.card.key, ...queueRef.current.map((c) => c.key)]);
    cache(step.card.items, "show");
    actions.undo();
  };

  /** A row of the Notiert list: one click, optimistic, Z takes it back. */
  const takeNote = (card: Card, option: CardOption) =>
    decide(card, { undo: option.undo }, () => option.run());
  const keepAll = () => {
    for (const card of noted) {
      const option = card.options.find((entry) => entry.swipe === "right");
      if (option) takeNote(card, option);
    }
  };

  const toggleDetail = (card: Card) => {
    if (card.detail) setDetail((open) => (open === card.key ? null : card.key));
    else card.open?.();
  };

  useShortcut("inbox.option", (event) => {
    const card = current();
    if (!card || (view === "list" && !opened)) return;
    const option = card.options[Number(event.key) - 1];
    if (option) choose(card, option);
  });
  useShortcut("inbox.right", () => void direct("right"));
  useShortcut("inbox.left", () => void direct("left"));
  useShortcut("inbox.next", goNext);
  useShortcut("inbox.prev", goBack);
  useShortcut("undo", undo);
  useShortcut("inbox.reply", () => {
    const card = current();
    if (card?.replies?.length) replyEls.current.get(0)?.focus();
  });
  useShortcut("inbox.detail", (event) => {
    if (inList) {
      if (selectedCard) setOpened(selectedCard.key);
      return;
    }
    const card = current();
    if (!card) return;
    // On a question Enter is the recommended answer, like → ; D opens details.
    if (event.key === "Enter" && card.question) void direct("right");
    else toggleDetail(card);
  });
  useShortcut("inbox.open", () => current()?.open?.());
  useShortcut(
    "close",
    () => {
      if (opened) setOpened(null);
      else setDetail(null);
    },
    { enabled: !!opened || detailOpen },
  );

  // Progress of this sitting: every card decided turns a block to chrome.
  const most = useRef(0);
  most.current = Math.max(most.current, queue.length);
  const decided = Math.max(0, most.current - queue.length);

  const push = usePushDevices(true);
  const count = queue.length;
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
    <Noted cards={noted} onChoose={takeNote} onKeepAll={keepAll} />
  );

  if (!head && !selectedCard && !leaving.length)
    return (
      <>
        <EmptyState
          className="min-h-[50vh]"
          hint={text.emptyHint}
          action={
            canSetUpPush ? (
              <button
                type="button"
                onClick={() => openSettings()}
                className="press min-h-11 rounded-control px-3 text-meta font-semibold text-strom outline-none focus-visible:outline-2 focus-visible:outline-strom"
              >
                {text.push}
              </button>
            ) : undefined
          }
        >
          <span className="mb-3 flex justify-center">
            <StateRing state="done" size={44} />
          </span>
          <span className="block text-[22px] leading-7 font-semibold text-text">
            {text.empty}
          </span>
        </EmptyState>
        {notedList}
      </>
    );

  const labelOf = (card: Card, dir: Swipe) => {
    const option = card.options.find((entry) => entry.swipe === dir);
    if (option)
      return {
        label: option.arm ? `${option.label} …` : option.label,
        tone:
          option.tone === "danger"
            ? ("danger" as const)
            : dir === "right"
              ? ("primary" as const)
              : ("plain" as const),
      };
    return dir === "left" && view === "stack" && queue.length > 1
      ? { label: text.swipeNext, tone: "plain" as const }
      : null;
  };

  return (
    <div
      ref={root}
      tabIndex={-1}
      className="flex w-full flex-col items-center outline-none"
    >
      <div className="mb-3 flex w-full items-center justify-between gap-3">
        <ViewSwitch view={view} onChange={setView} />
        <div
          className="day-blocks [--block:13px] max-md:hidden"
          aria-hidden="true"
        >
          {Array.from({ length: Math.min(most.current, 24) }, (_, index) => (
            <i
              // biome-ignore lint/suspicious/noArrayIndexKey: blocks have no identity, only an order
              key={index}
              data-state={index < decided ? "done" : undefined}
              style={{
                ["--bx" as string]: `${(index * 37 + 12) % 100}%`,
                ["--by" as string]: `${(index * 53 + 30) % 100}%`,
              }}
            />
          ))}
        </div>
      </div>

      {inList ? (
        <List
          cards={queue}
          selected={Math.min(selected, Math.max(0, queue.length - 1))}
          onSelect={setSelected}
          onOpen={() => {
            const card =
              queueRef.current[Math.min(selected, queueRef.current.length - 1)];
            if (card) setOpened(card.key);
          }}
        />
      ) : (
        // One size for every card, so nothing moves between kinds.
        <div className="relative h-[clamp(540px,calc(100dvh-300px),660px)] w-full">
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
              depth={depth}
              leave={leave}
              interactive={!leave && depth === 0}
              draft={!!card.draft}
              labels={{
                right: labelOf(card, "right"),
                left: labelOf(card, "left"),
              }}
              reduced={reduced}
              settling={leaving.length > 0}
              onSwipe={(dir, velocity) => direct(dir, velocity)}
              onTap={() => toggleDetail(card)}
              onGone={() =>
                setLeaving((l) =>
                  l.filter((entry) => entry.card.key !== card.key),
                )
              }
            >
              <CardFrame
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
                replyRefs={(index) => (element) => {
                  if (element) replyEls.current.set(index, element);
                  else replyEls.current.delete(index);
                }}
              />
            </StackCard>
          ))}
        </div>
      )}

      <nav
        aria-label="Stapel"
        className="mt-11 flex h-11 w-full items-center justify-between gap-1 text-meta"
      >
        <FooterButton
          label={opened ? text.toList : text.back}
          shortcut={opened ? "close" : "inbox.prev"}
          disabled={!opened && queue.length < 2}
          onClick={() => (opened ? setOpened(null) : goBack())}
        />
        <FooterButton label={text.undo} shortcut="undo" onClick={undo} />
        <FooterButton
          label={text.open}
          shortcut={active?.detail || inList ? "inbox.detail" : "inbox.open"}
          disabled={!active || (!active.open && !active.detail && !inList)}
          onClick={() => {
            if (!active) return;
            if (inList) setOpened(active.key);
            else toggleDetail(active);
          }}
        />
        <FooterButton
          label={text.next}
          shortcut="inbox.next"
          disabled={opened ? true : queue.length < 2}
          onClick={goNext}
        />
      </nav>

      <Dialog
        open={!!picker}
        onOpenChange={(open) => {
          if (!open && picker) {
            picker.done(undefined);
            setPicker(null);
          }
        }}
        title={text.to}
        hideTitle
        animated={false}
        placement="top"
        className="w-[min(480px,calc(100vw-32px))] overflow-hidden"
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

function ViewSwitch({
  view,
  onChange,
}: {
  view: View;
  onChange: (view: View) => void;
}) {
  return (
    <div className="flex items-center rounded-full bg-fill-1 p-0.5 text-meta font-medium shadow-[inset_0_0_0_1px_var(--color-line)]">
      {(["stack", "list"] as const).map((entry) => (
        <button
          key={entry}
          type="button"
          aria-pressed={view === entry}
          onClick={() => onChange(entry)}
          className={cx(
            "press min-h-11 rounded-full px-4 outline-none transition-[background-color,color] duration-150 focus-visible:outline-2 focus-visible:outline-strom",
            view === entry
              ? "bg-fill-3 text-text"
              : "text-text-2 hover-fine:text-text",
          )}
        >
          {entry === "stack" ? text.stack : text.list}
        </button>
      ))}
    </div>
  );
}

function FooterButton({
  label,
  shortcut,
  disabled,
  onClick,
}: {
  label: string;
  shortcut: ShortcutId;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      className="press flex min-h-11 min-w-11 flex-1 items-center justify-center gap-2 rounded-control px-2 font-medium text-text-2 outline-none transition-opacity hover-fine:text-text focus-visible:outline-2 focus-visible:outline-strom disabled:opacity-30"
    >
      <Kbd shortcut={shortcut} />
      {label}
    </button>
  );
}
