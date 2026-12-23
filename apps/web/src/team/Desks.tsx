import { useQueryClient } from "@tanstack/react-query";
import { Link, useLocation, useNavigate } from "@tanstack/react-router";
import type { DeskState } from "@zack/core/desks";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { promptQuery } from "../agents/queries";
import { useLanguage, useT } from "../i18n";
import { bringUp } from "../inbox/pile-control";
import { copyTick } from "../settings/sound";
import { useClassic, useView } from "../settings/view";
import { useAllTasks } from "../shell/start";
import { dropClass, type TaskDrop, useTaskDrop } from "../tasks/task-drag";
import { cx } from "../ui/cx";
import { IconArrowUp } from "../ui/icons";
import { useNarrow } from "../ui/media";
import { toast } from "../ui/Toast";
import { Parcel, SeatFigure } from "./Figure";
import { type Seat, seatName, useDesks } from "./use-desks";

/** The one line under a name. */
export function useSeatLine() {
  const t = useT();
  return (seat: Pick<Seat, "state" | "about">) =>
    seat.state === "works"
      ? (seat.about?.title ?? t("desks.works"))
      : t(`desks.${seat.state}` as const);
}

export const seatDrop = ({ actor }: Seat): TaskDrop => ({
  kind: "person",
  handle: actor.handle,
  name: seatName(actor),
  agent: actor.kind === "agent",
});

const place =
  "relative flex w-[116px] shrink-0 flex-col rounded-[14px] px-[5px] pt-[5px] pb-1 text-left outline-none transition-[background-color,box-shadow] duration-150 hover-fine:bg-fill-1 focus-visible:outline-solid max-md:w-[98px] max-md:px-1";
const figure =
  "block h-[70px] w-[100px] max-md:h-[56px] max-md:w-[80px]" as const;

function Labels({
  name,
  line,
  state,
}: {
  name: string;
  line: ReactNode;
  state?: DeskState;
}) {
  return (
    <>
      <span className="mt-[3px] block truncate text-[14px] leading-[17px] font-semibold text-text max-md:text-[13px]">
        {name}
      </span>
      <span
        className={cx(
          "block truncate text-[13px] leading-4 max-md:text-[12px]",
          state === "asks" ? "text-glut-ink" : "text-text-2",
        )}
      >
        {line}
      </span>
    </>
  );
}

/**
 * The shelf at the foot of every page: you, the people, the agents, each at
 * their desk, and a free one. It says at a glance who works, who hands over
 * to whom and who stands still until you act. A desk opens that person's
 * tasks; a task dropped on it is theirs. The last button opens the room. On a
 * phone the shelf floats at the foot; in Classic the dock is there, so it
 * stands above the page.
 */
export function Desks() {
  const t = useT();
  const { me, seats, waiting } = useDesks();
  const line = useSeatLine();
  const classic = useClassic();
  const room = useLocation({ select: ({ pathname }) => pathname === "/team" });
  const who = useLocation({
    select: ({ pathname, search }) =>
      pathname === "/" ? (search as { wer?: string }).wer : undefined,
  });
  // The room has the same desks, larger; Classic shows the team as a list.
  if (room && !classic) return null;
  const people = seats.filter((seat) => seat.actor.kind === "human");
  const agents = seats.filter((seat) => seat.actor.kind === "agent");
  const awaited = new Set(seats.flatMap((seat) => seat.to ?? []));
  return (
    <nav
      aria-label={t("desks.label")}
      data-lens="clear"
      className="desks glass-pane relative z-20 mx-[18px] mt-1 mb-3 flex shrink-0 items-end rounded-[26px] px-3 pt-1.5 pb-2 max-md:fixed max-md:inset-x-2 max-md:bottom-[max(8px,var(--safe-bottom))] max-md:m-0 max-md:rounded-[22px] max-md:px-2 max-md:pt-1 max-md:pb-1.5 classic:max-md:static classic:max-md:order-first classic:max-md:mx-2 classic:max-md:mt-[calc(var(--safe-top)+8px)]"
    >
      {/* More desks than fit slide under a soft edge, never under the key. */}
      <div className="no-scrollbar flex min-w-0 flex-1 items-end overflow-x-auto overscroll-x-contain [mask-image:linear-gradient(to_right,#000_calc(100%-22px),transparent)]">
        <Link to="/inbox" className={place}>
          <SeatFigure
            kind="human"
            state={waiting ? "idle" : "works"}
            papers={waiting}
            className={figure}
          />
          <Labels
            name={t("desks.you")}
            line={t("desks.yours", { count: waiting })}
          />
          <span className="sr-only">{me.name}</span>
        </Link>
        <Gap />
        {people.map((seat) => (
          <DeskLink
            key={seat.handle}
            seat={seat}
            line={line(seat)}
            open={who === seat.handle}
          />
        ))}
        {people.length > 0 && agents.length > 0 && <Gap />}
        {agents.map((seat) => (
          <DeskLink
            key={seat.handle}
            seat={seat}
            line={line(seat)}
            open={who === seat.handle}
            awaits={awaited.has(seat.handle)}
          />
        ))}
        <FreeDesk />
      </div>
      <Link
        to="/team"
        aria-label={t("desks.openTeam")}
        className="key press ml-1 grid shrink-0 place-content-center justify-items-center gap-1 self-stretch rounded-[16px] px-3.5 text-[14px] font-semibold outline-none focus-visible:outline-solid max-md:order-first max-md:mr-1.5 max-md:ml-0 max-md:px-2.5 max-md:text-[13px]"
        data-key
      >
        <IconArrowUp size={15} className="justify-self-center" />
        {t("desks.team")}
      </Link>
    </nav>
  );
}

const Gap = () => (
  <span
    aria-hidden="true"
    className="mx-1.5 mb-3 h-[78px] w-px shrink-0 self-end bg-line-strong max-md:mx-1 max-md:h-[60px]"
  />
);

function DeskLink({
  seat,
  line,
  open,
  awaits = false,
}: {
  seat: Seat;
  line: string;
  open: boolean;
  /** Another agent's hand-over is on its way here, once released. */
  awaits?: boolean;
}) {
  const drop = useTaskDrop<HTMLAnchorElement>(seatDrop(seat));
  const everybody = useAllTasks();
  const { pile } = useView();
  // With the pile put away, the question itself is where the press leads.
  const card = !open && !pile && !!seat.asks?.request;
  const name = seatName(seat.actor);
  const narrow = useNarrow();
  const arrived = useArrived(awaits);
  return (
    <Link
      ref={drop.ref}
      to={card ? "/inbox" : "/"}
      search={card ? {} : open ? everybody.search : { wer: seat.handle }}
      // Whoever waits for you brings their question along.
      onClick={() => {
        if (!open && (card || !narrow) && seat.asks?.request)
          bringUp(seat.asks.request);
      }}
      aria-current={open || undefined}
      title={`${name}: ${seat.about?.title ?? line}`}
      data-seat={seat.handle}
      data-state={seat.state}
      className={cx(
        place,
        open && "bg-fill-2 shadow-[inset_0_0_0_1px_var(--color-line-strong)]",
        dropClass[drop.phase],
      )}
    >
      <SeatFigure
        kind={seat.actor.kind}
        state={seat.state}
        className={figure}
      />
      {seat.state === "hands" && (
        <Parcel className="parcel absolute top-[30px] -right-[17px] z-10 h-[23px] w-[34px] max-md:top-[22px] max-md:w-[28px]" />
      )}
      {arrived && (
        <Parcel className="parcel-in absolute top-[30px] right-5 z-10 h-[23px] w-[34px]" />
      )}
      <Labels name={name} line={line} state={seat.state} />
    </Link>
  );
}

/**
 * True for a moment after a hand-over to this desk was released: the parcel
 * that lay beside it comes over.
 */
function useArrived(coming: boolean) {
  const [arrived, setArrived] = useState(false);
  const before = useRef(coming);
  useEffect(() => {
    const was = before.current;
    before.current = coming;
    if (!was || coming) return;
    setArrived(true);
    const timer = setTimeout(() => setArrived(false), 1200);
    return () => clearTimeout(timer);
  }, [coming]);
  return arrived;
}

/** The free desk: one click copies the prompt that seats an agent there. */
function FreeDesk() {
  const t = useT();
  const connect = useConnect();
  return (
    <button type="button" onClick={connect} className={place}>
      <SeatFigure kind="agent" state="free" className={figure} />
      <Labels name={t("desks.free")} line={t("desks.connect")} />
    </button>
  );
}

/** Copies the prompt that connects an agent and shows the page about it. */
export function useConnect() {
  const t = useT();
  const language = useLanguage();
  const client = useQueryClient();
  const navigate = useNavigate();
  return () => {
    void client
      .query(promptQuery(language))
      .then(({ prompt }) => navigator.clipboard.writeText(prompt))
      .then(() => {
        copyTick();
        toast(t("agentsConnect.copied"));
      })
      // The page has the prompt too, with its own button and its own error.
      .catch(() => undefined);
    void navigate({ to: "/agents" });
  };
}
