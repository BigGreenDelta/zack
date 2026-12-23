import { Link } from "@tanstack/react-router";
import { useT } from "../i18n";
import { useOpenTask } from "../shell/shell-state";
import { LiveDigits, useTimer } from "../time/Timer";
import { Button } from "../ui/Button";
import { IconClock, IconPause } from "../ui/icons";

/** Classic's timer: at the foot of the rail, and over the dock on a phone. */
export function RailTimer({
  mobile,
  collapsed,
  onStart,
}: {
  mobile?: boolean;
  collapsed?: boolean;
  onStart?: () => void;
}) {
  const t = useT();
  const timer = useTimer();
  const openTask = useOpenTask();
  if (!timer) return null;
  const { entry } = timer;
  if (!entry) {
    if (mobile) return null;
    return (
      <Button
        variant="ghost"
        shortcut={collapsed ? undefined : "time.toggle"}
        square={collapsed}
        className={collapsed ? "" : "w-full !justify-start"}
        icon={<IconClock size={17} />}
        aria-label={t("webTime.timerStarten")}
        onClick={() => {
          onStart?.();
          timer.openStart();
        }}
      >
        {!collapsed && t("webTime.timerStarten")}
      </Button>
    );
  }
  const label =
    entry.task?.title ?? entry.project?.name ?? t("webTime.timerLaeuft");
  const overdue = Boolean(timer.runaway);
  if (collapsed)
    return (
      <Button
        square
        variant="secondary"
        title={label}
        aria-label={t("webTime.timerStoppen")}
        icon={<IconPause size={15} />}
        onClick={timer.stop}
      />
    );
  return (
    <div
      className={
        mobile
          ? "glass-float rim fixed inset-x-3 z-20 flex h-11 items-center gap-2 rounded-full px-3 md:hidden [bottom:calc(var(--dock)-6px)]"
          : "glass-tile flex min-h-11 items-center gap-2 rounded-card px-2.5"
      }
    >
      {overdue ? (
        <button
          type="button"
          onClick={timer.ask}
          className="size-2 shrink-0 rounded-full bg-glut"
          aria-label={t("webTime.timerLaeuftZuLange")}
          title={t("webTime.laeuftZuLange")}
        />
      ) : (
        <span className="size-1.5 shrink-0 rounded-full bg-strom" />
      )}
      <span className="shrink-0 text-[12px] font-semibold text-strom">
        {timer.clock && (
          <LiveDigits
            key={entry.startedAt}
            startedAt={entry.startedAt}
            clock={timer.clock}
          />
        )}
      </span>
      {entry.task ? (
        <button
          type="button"
          className="min-w-0 flex-1 truncate text-left text-[12px] text-text-2"
          onClick={() => openTask(entry.task?.num ?? 0)}
          title={label}
        >
          {label}
        </button>
      ) : (
        <Link
          to="/zeit"
          className="min-w-0 flex-1 truncate text-[12px] text-text-2"
          title={label}
        >
          {label}
        </Link>
      )}
      <Button
        size="sm"
        square
        variant="ghost"
        aria-label={t("webTime.timerStoppen")}
        title={t("webTime.timerStoppen")}
        icon={<IconPause size={15} />}
        disabled={timer.busy}
        onClick={timer.stop}
      />
    </div>
  );
}
