import { useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useRouter } from "@tanstack/react-router";
import {
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { InvitationsDialog } from "../access/Invitations";
import { promptQuery } from "../agents/queries";
import { useLanguage, useT } from "../i18n";
import { Pile, useBringUp } from "../inbox/Pile";
import { release, useTopRequest } from "../inbox/pile-control";
import { useShortcut } from "../keyboard/registry";
import { useMe } from "../shell/data";
import { lastPlace } from "../shell/last-place";
import { useOpenTask } from "../shell/shell-state";
import { TeamRuns } from "../tasks/AgentRuns";
import { useTaskKeyLookup } from "../tasks/key-index";
import { blockerText } from "../tasks/labels";
import { pinboardFilter } from "../tasks/model";
import { useTasks } from "../tasks/queries";
import { dropClass, useTaskDrop } from "../tasks/task-drag";
import { cx } from "../ui/cx";
import { IconClose } from "../ui/icons";
import { useNarrow } from "../ui/media";
import { useReducedMotion } from "../ui/metal-budget";
import { seatDrop, useConnect } from "./Desks";
import { BodyFigure, DeskFigure, Papers, Parcel, SeatFigure } from "./Figure";
import { type Seat, seatName, useDesks } from "./use-desks";

/** Who comes to my desk: everybody stopped on me, except who a hand-over goes to. */
const comes = (seat: Seat) =>
  seat.state === "asks" && seat.asks?.to !== seat.handle;
/** This many stand at my desk; more would stand on each other's feet. */
const QUEUE = 5;

/**
 * The team room: the same desks as on the shelf, seen from above and with
 * room to move. Whoever is stopped on you stands at your desk; answer them
 * and they walk back and go on. A hand-over lies as a parcel between two
 * agents until you release it. Everything here comes from the reads the rest
 * of the app shows; nobody types who does not work.
 */
export function Room() {
  const t = useT();
  const { me, seats: ordered, waiting } = useDesks();
  const seats = useSeating(ordered);
  const phone = useNarrow();
  const router = useRouter();
  const navigate = useNavigate();
  const top = useTopRequest();
  const root = useRef<HTMLDivElement>(null);
  const queue = useMemo(() => seats.filter(comes).slice(0, QUEUE), [seats]);
  const standing = useMemo(
    () => new Set(queue.map((seat) => seat.handle)),
    [queue],
  );
  const { walks, arrive } = useWalks(root, seats, standing);
  const walking = new Set(walks.map((walk) => walk.handle));
  // Back to where the room was opened, whatever was looked at in between.
  const close = () => router.history.push(lastPlace());
  useShortcut("close", close);

  const bringUp = useBringUp(!phone);
  const meet = (seat: Seat) => {
    if (seat.asks?.request) bringUp(seat.asks.request);
    else void navigate({ to: "/" });
  };

  return (
    <div
      ref={root}
      className="relative mx-auto max-w-[1360px] max-md:glass-pane max-md:rounded-[22px] max-md:pb-6 md:grid md:h-full md:grid-cols-[minmax(340px,400px)_minmax(0,1fr)] md:gap-3 md:pb-3"
    >
      <h1 className="sr-only">{t("nav.team")}</h1>
      <div className="flex min-h-0 flex-col gap-3">
        {!phone && (
          <div className="min-h-0 flex-1">
            <Pile />
          </div>
        )}
        <section
          aria-label={t("desks.you")}
          data-lens={phone ? undefined : "clear"}
          className="relative flex h-[172px] shrink-0 items-end px-5 pb-3.5 md:glass-pane md:rounded-stack max-md:mt-12 max-md:h-[170px] max-md:px-3"
        >
          <Link
            to="/inbox"
            className="block w-[120px] shrink-0 rounded-[14px] outline-none focus-visible:outline-solid"
          >
            <span className="relative block h-[84px] w-[120px]">
              <DeskFigure lit={!waiting} className="absolute inset-0" />
              <BodyFigure
                kind="human"
                pose={waiting ? "sit" : "type"}
                className="absolute inset-0"
              />
              <svg
                viewBox="0 0 100 70"
                aria-hidden="true"
                className="absolute inset-0"
              >
                <Papers count={waiting} />
              </svg>
            </span>
            <span className="mt-1 block font-semibold text-text">
              {t("desks.you")}
            </span>
            <span className="block truncate text-meta whitespace-nowrap text-text-2">
              {t("desks.yours", { count: waiting })}
            </span>
          </Link>
          <div className="flex h-full min-w-0 flex-1 items-end">
            {queue.map((seat) => (
              <Visitor
                key={seat.handle}
                seat={seat}
                hidden={walking.has(seat.handle)}
                current={!!top && seat.asks?.request === top}
                onMeet={() => meet(seat)}
              />
            ))}
          </div>
          <span className="sr-only">{me.name}</span>
        </section>
      </div>

      <section
        aria-label={t("desks.label")}
        data-lens={phone ? undefined : ""}
        className="md:glass-pane relative min-h-0 md:overflow-y-auto md:rounded-stack"
      >
        {/* People in the first rows, then the agents in rows of their own: who
            hands over and who gets it sit side by side. */}
        {(["human", "agent"] as const).map((kind) => (
          <div
            key={kind}
            className="grid grid-cols-2 gap-x-3 gap-y-7 p-3 pt-6 md:grid-cols-[repeat(auto-fill,minmax(196px,1fr))] empty:hidden md:gap-y-9 md:px-5 md:first:pt-[60px]"
          >
            {seats
              .filter((seat) => seat.actor.kind === kind)
              .map((seat) => (
                <SeatPlace
                  key={seat.handle}
                  seat={seat}
                  away={standing.has(seat.handle) || walking.has(seat.handle)}
                  returning={
                    walking.has(seat.handle) && !standing.has(seat.handle)
                  }
                  giver={
                    seats.find((other) => other.to === seat.handle)?.asks
                      ?.request
                  }
                />
              ))}
            {kind === "agent" && <FreePlace />}
          </div>
        ))}
        <RoomFoot />
      </section>

      <button
        type="button"
        onClick={close}
        className="glass-dense press absolute z-20 flex h-10 items-center gap-2 rounded-[20px] pr-4 pl-3 font-semibold text-text outline-none focus-visible:outline-solid max-md:top-1.5 max-md:right-2 md:top-3 md:right-3 pointer-coarse:h-11"
      >
        <IconClose size={14} />
        {t("desks.closeTeam")}
      </button>

      {walks.map((walk) => (
        <Walker key={walk.id} walk={walk} onArrive={arrive} />
      ))}
    </div>
  );
}

/** Someone who stands at my desk with a question. */
function Visitor({
  seat,
  hidden,
  current,
  onMeet,
}: {
  seat: Seat;
  hidden: boolean;
  current: boolean;
  onMeet: () => void;
}) {
  const t = useT();
  const name = seatName(seat.actor);
  return (
    <button
      type="button"
      data-spot={`queue:${seat.handle}`}
      onClick={onMeet}
      title={seat.asks?.title}
      aria-label={`${name}: ${t("desks.asks")}`}
      className={cx(
        "walker relative h-[128px] min-w-0 flex-[0_1_84px] rounded-[12px] text-left outline-none focus-visible:outline-solid",
        hidden && "invisible",
      )}
      data-pose="stand"
    >
      <span
        aria-hidden="true"
        className="asks-mark absolute top-0 left-3 text-[21px] leading-none font-bold text-glut-ink"
      >
        ?
      </span>
      {/* Turned to me. The drawing is wider than its place: it must not take
          the press meant for a neighbour. */}
      <span className="pointer-events-none absolute top-[22px] left-0 block h-[84px] w-[120px] origin-[27px_50%] -scale-x-100">
        <BodyFigure kind={seat.actor.kind} pose="stand" />
      </span>
      <span
        className={cx(
          "absolute bottom-0 left-0 block w-full truncate text-center text-[13px] leading-[18px] font-semibold text-text",
          current && "underline decoration-2 underline-offset-4",
        )}
      >
        {name}
      </span>
    </button>
  );
}

/** One desk: who, at what, and how it goes on. A task dropped here is theirs. */
function SeatPlace({
  seat,
  away,
  returning,
  giver,
}: {
  seat: Seat;
  /** They are at my desk, or on the way. */
  away: boolean;
  returning: boolean;
  /** The request of the hand-over that comes here once released. */
  giver?: string;
}) {
  const t = useT();
  const openTask = useOpenTask();
  const drop = useTaskDrop<HTMLElement>(seatDrop(seat));
  const { actor, state, about } = seat;
  const keyFor = useTaskKeyLookup(!!about?.blockedBy?.length);
  const busy = !away && (state === "works" || state === "hands");
  const blocker = about ? blockerText(t, about, keyFor) : null;
  const line = returning
    ? t("desks.walksBack")
    : state === "hands"
      ? t("desks.handsTo", { to: seat.to ?? "" })
      : giver
        ? t("desks.needsRelease")
        : state === "asks"
          ? seat.asks?.title
            ? t("desks.waitsFor", { title: seat.asks.title })
            : t("desks.waitsForYou")
          : state === "works"
            ? (about?.stand?.next ?? t("desks.works"))
            : state === "waits"
              ? t("desks.blockedBy", { reason: blocker ?? "" })
              : actor.kind === "human" && !actor.signedIn
                ? t("webRoutes.teamNotSignedIn")
                : t("desks.idle");
  return (
    <article
      ref={drop.ref}
      aria-label={seatName(actor)}
      data-seat={actor.handle}
      data-state={state}
      className={cx(
        "relative min-w-0 rounded-[16px] p-2 text-left",
        dropClass[drop.phase],
      )}
    >
      <span
        data-spot={`seat:${actor.handle}`}
        className="relative block h-[70px] w-[100px] md:h-[84px] md:w-[120px]"
      >
        <DeskFigure lit={busy} className="absolute inset-0" />
        {!away && (
          <BodyFigure
            kind={actor.kind}
            pose={busy ? "type" : "sit"}
            className="absolute inset-0"
          />
        )}
      </span>
      {state === "hands" && seat.asks?.request && (
        <Handover request={seat.asks.request} />
      )}
      <Link
        to="/"
        search={{ wer: actor.handle }}
        aria-label={t("desks.tasksOf", { name: seatName(actor) })}
        className="mt-1.5 block w-fit max-w-full truncate rounded-[6px] font-semibold text-text outline-none hover-fine:underline focus-visible:outline-solid"
      >
        {seatName(actor)}
      </Link>
      {about && (
        <button
          type="button"
          onClick={() => openTask(about.num)}
          className="line-clamp-2 max-w-full rounded-[6px] text-left leading-[20px] text-text outline-none hover-fine:underline focus-visible:outline-solid"
        >
          {about.title}
        </button>
      )}
      <p
        className={cx(
          "line-clamp-3 text-meta wrap-anywhere hyphens-auto",
          state === "asks" && !returning ? "text-glut-ink" : "text-text-2",
        )}
      >
        {line}
      </p>
      {busy && actor.kind === "agent" && (
        <span className="livebar mt-1.5 block" aria-hidden="true" />
      )}
    </article>
  );
}

/** The parcel on its way to the next desk: it goes when you release it. */
function Handover({ request }: { request: string }) {
  const t = useT();
  // Without the pile on screen, its card says what is released.
  const bringUp = useBringUp();
  return (
    <>
      <span
        aria-hidden="true"
        className="handover absolute top-[62px] right-0 left-[124px] max-md:top-[52px] max-md:left-[104px]"
      />
      <button
        type="button"
        data-release={request}
        onClick={() => {
          if (!release(request)) bringUp(request);
        }}
        className="glass-dense press absolute top-[-22px] right-[-10px] z-10 grid justify-items-center gap-1 rounded-[16px] px-3 pt-2 pb-1.5 text-meta font-semibold text-text outline-none focus-visible:outline-solid max-md:right-0"
      >
        <Parcel className="parcel h-[18px] w-[27px]" />
        {t("webInbox.approve")}
      </button>
    </>
  );
}

/** Room for one more: one click copies the prompt that seats an agent here. */
function FreePlace() {
  const t = useT();
  const language = useLanguage();
  const client = useQueryClient();
  const connect = useConnect();
  // Fetched while you look, so the click copies at once.
  useEffect(() => {
    void client.query(promptQuery(language)).catch(() => undefined);
  }, [client, language]);
  return (
    <article className="min-w-0 p-2">
      <SeatFigure
        kind="agent"
        state="free"
        className="h-[70px] w-[100px] md:h-[84px] md:w-[120px]"
      />
      <p className="mt-1.5 font-semibold text-text">{t("desks.free")}</p>
      <p className="text-meta text-text-2">{t("desks.connectHint")}</p>
      <button
        type="button"
        onClick={connect}
        className="touch-hit mt-0.5 rounded-[6px] font-medium text-text underline decoration-line-strong underline-offset-4 outline-none hover-fine:decoration-text focus-visible:outline-solid"
      >
        {t("desks.connect")}
      </button>
    </article>
  );
}

/** What does not sit at a desk: running processes, open work, new people. */
function RoomFoot() {
  const t = useT();
  const me = useMe();
  const [inviting, setInviting] = useState(false);
  const { tasks: unassigned } = useTasks(pinboardFilter);
  const canInvite = me.role === "owner" && me.kind === "human";
  const link =
    "press touch-hit rounded-[8px] px-2 py-1 text-meta font-medium text-text-2 outline-none hover-fine:text-text focus-visible:outline-solid";
  return (
    <footer className="px-5 pb-4 max-md:px-3">
      <TeamRuns />
      <div className="-mx-2 flex flex-wrap items-center gap-x-3">
        {unassigned.length > 0 && (
          <Link to="/pinnwand" className={link}>
            {t("webRoutes.teamUnassigned")}{" "}
            <span className="tabular">{unassigned.length}</span>
          </Link>
        )}
        {canInvite && (
          <button
            type="button"
            className={link}
            onClick={() => setInviting(true)}
          >
            {t("webAccess.inviteButton")}
          </button>
        )}
      </div>
      {canInvite && (
        <InvitationsDialog open={inviting} onOpenChange={setInviting} />
      )}
    </footer>
  );
}

/**
 * Nobody changes desks while you look: whoever is done with one thing goes on
 * at the same place. Only a new hand-over seats the two side by side.
 */
function useSeating(ordered: Seat[]) {
  const [places, setPlaces] = useState<string[]>([]);
  const at = (handle: string) => places.indexOf(handle);
  const apart = ordered.some(
    (seat) => seat.to && at(seat.to) !== at(seat.handle) + 1,
  );
  const known = ordered.every((seat) => at(seat.handle) >= 0);
  if (!places.length || apart || !known) {
    const next = ordered.map((seat) => seat.handle);
    if (next.join() !== places.join()) setPlaces(next);
  }
  return useMemo(
    () =>
      places.length
        ? ordered.toSorted(
            (a, b) => places.indexOf(a.handle) - places.indexOf(b.handle),
          )
        : ordered,
    [ordered, places],
  );
}

type Point = { x: number; y: number };
type Walk = {
  id: string;
  handle: string;
  kind: "human" | "agent";
  from: Point;
  to: Point;
};

/**
 * Who changed places since the last look walks there: from their desk to
 * mine, and back once I answered. On opening the room everybody comes from
 * their own desk. Where the ends are is measured, never computed.
 */
function useWalks(
  root: RefObject<HTMLDivElement | null>,
  seats: Seat[],
  standing: ReadonlySet<string>,
) {
  const reduced = useReducedMotion();
  const [walks, setWalks] = useState<Walk[]>([]);
  const before = useRef<ReadonlySet<string>>(new Set());
  /** Where each visitor stood, for the way back when their place is gone. */
  const stood = useRef(new Map<string, Point>());
  const count = useRef(0);
  useLayoutEffect(() => {
    const box = root.current?.getBoundingClientRect();
    if (!box) return;
    const at = (name: string): Point | undefined => {
      const place = root.current?.querySelector(
        `[data-spot="${CSS.escape(name)}"]`,
      );
      const rect = place?.getBoundingClientRect();
      return rect && { x: rect.left - box.left, y: rect.top - box.top };
    };
    const was = before.current;
    before.current = standing;
    const next: Walk[] = [];
    if (!reduced)
      for (const { handle, actor } of seats) {
        const now = standing.has(handle);
        if (now === was.has(handle)) continue;
        const seat = at(`seat:${handle}`);
        const mine = now ? at(`queue:${handle}`) : stood.current.get(handle);
        if (!seat || !mine) continue;
        // The figure in my queue starts a little lower than its button.
        const place = { x: mine.x, y: mine.y + 22 };
        next.push({
          id: `${handle}-${++count.current}`,
          handle,
          kind: actor.kind,
          from: now ? seat : place,
          to: now ? place : seat,
        });
      }
    for (const handle of standing) {
      const place = at(`queue:${handle}`);
      if (place) stood.current.set(handle, place);
    }
    if (next.length)
      setWalks((current) => [
        ...current.filter(
          (walk) => !next.some(({ handle }) => handle === walk.handle),
        ),
        ...next,
      ]);
  }, [root, seats, standing, reduced]);
  const arrive = useCallback(
    (id: string) =>
      setWalks((current) => current.filter((walk) => walk.id !== id)),
    [],
  );
  return { walks, arrive };
}

/** A figure on its way across the room. */
function Walker({
  walk,
  onArrive,
}: {
  walk: Walk;
  onArrive: (id: string) => void;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const { id, from, to } = walk;
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const way = Math.hypot(to.x - from.x, to.y - from.y);
    const animation = element.animate(
      [
        { transform: `translate(${from.x}px, ${from.y}px)` },
        { transform: `translate(${to.x}px, ${to.y}px)` },
      ],
      {
        duration: Math.min(2600, 500 + way * 3.1),
        easing: "cubic-bezier(0.4, 0, 0.5, 1)",
        fill: "both",
      },
    );
    animation.onfinish = () => onArrive(id);
    return () => {
      animation.onfinish = null;
      animation.cancel();
    };
  }, [id, from, to, onArrive]);
  return (
    <span
      ref={ref}
      aria-hidden="true"
      data-pose="walk"
      className="walker pointer-events-none absolute top-0 left-0 z-30 block h-[84px] w-[120px]"
    >
      <span
        className={cx(
          "block size-full origin-[27px_50%]",
          to.x < from.x && "-scale-x-100",
        )}
      >
        <BodyFigure kind={walk.kind} pose="walk" />
      </span>
    </span>
  );
}
