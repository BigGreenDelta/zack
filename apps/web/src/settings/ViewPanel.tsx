import {
  accents,
  accentTones,
  type Design,
  densities,
  designs,
  looks,
  type Surface,
  starts,
  type View,
} from "@zack/core/view";
import { type ReactNode, useEffect, useRef } from "react";
import { type PlainKey, useT } from "../i18n";
import { useShortcut } from "../keyboard/registry";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { BottomSheet } from "../ui/Dialog";
import { IconClose } from "../ui/icons";
import { useNarrow } from "../ui/media";
import { toast, undoToast } from "../ui/Toast";
import { Toggle } from "./Toggle";
import {
  changeView,
  resetView,
  type Shown,
  type ShownLook,
  useView,
} from "./view";
import { closeViewPanel, useViewPanel } from "./view-panel";

const surfaces = ["glass", "plain"] as const satisfies Surface[];

const words = {
  design: { glass: "view.glass", classic: "view.classic" },
  hint: { glass: "view.glassHint", classic: "view.classicHint" },
  surface: { glass: "view.surfaceGlass", plain: "view.surfacePlain" },
  look: {
    light: "view.lookLight",
    dark: "view.lookDark",
    auto: "view.lookAuto",
  },
  density: {
    compact: "view.densityCompact",
    standard: "view.densityStandard",
    airy: "view.densityAiry",
  },
  accent: {
    standard: "view.accentStandard",
    graphite: "view.accentGraphite",
    titan: "view.accentTitan",
    copper: "view.accentCopper",
    petrol: "view.accentPetrol",
  },
  start: { all: "view.startAll", day: "view.startDay" },
} as const satisfies Record<string, Record<string, PlainKey>>;

/**
 * "Ansicht anpassen": everything a person can set about how Zack looks, on
 * one small sheet. It is not modal and stays where it is while the design
 * changes behind it, so the app itself is the preview.
 */
export function ViewPanel() {
  const t = useT();
  const open = useViewPanel();
  const phone = useNarrow();
  if (phone)
    return (
      <BottomSheet
        open={open}
        onOpenChange={(next) => !next && closeViewPanel()}
        title={t("view.title")}
        // The app above it is the preview.
        clear
        className="!max-h-[62dvh]"
      >
        <h2 className="shrink-0 px-5 pb-2 text-title font-semibold text-text">
          {t("view.title")}
        </h2>
        <div className="scroll-fade min-h-0 flex-1 overflow-y-auto overscroll-contain px-5 pt-1 pb-3">
          <Choices />
        </div>
        <Foot className="px-5 pb-[max(14px,var(--safe-bottom))]" />
      </BottomSheet>
    );
  return open ? <Floating /> : null;
}

function Floating() {
  const t = useT();
  const panel = useRef<HTMLElement>(null);
  useShortcut("close", closeViewPanel, { scope: ["app", "panel"] });
  // The keyboard goes in with it and back out to where it was.
  useEffect(() => {
    const before = document.activeElement;
    const sheet = panel.current;
    sheet?.focus({ preventScroll: true });
    // Heard on the sheet itself, before anything on the page: an arrow or a
    // number in here must not answer the card behind it, and Esc closes this
    // sheet, not the task that may be open under it.
    const onKey = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.key === "[") return;
      event.stopPropagation();
      if (event.key !== "Escape" && event.key !== "V") return;
      event.preventDefault();
      closeViewPanel();
    };
    sheet?.addEventListener("keydown", onKey);
    return () => {
      sheet?.removeEventListener("keydown", onKey);
      const button = document.querySelector<HTMLElement>("[data-view-button]");
      const back =
        before instanceof HTMLElement && before.isConnected ? before : button;
      back?.focus({ preventScroll: true });
    };
  }, []);
  return (
    <section
      ref={panel}
      tabIndex={-1}
      aria-label={t("view.title")}
      data-view-panel
      className="glass-sheet rim rise-in fixed top-[66px] right-[18px] z-40 flex max-h-[calc(100dvh-84px)] w-[356px] flex-col rounded-stack outline-none"
    >
      <header className="flex shrink-0 items-center gap-2 pt-3.5 pr-3 pb-1 pl-5">
        <h2 className="flex-1 text-title font-semibold text-text">
          {t("view.title")}
        </h2>
        <Button
          variant="ghost"
          size="sm"
          square
          aria-label={t("view.close")}
          icon={<IconClose size={14} />}
          onClick={closeViewPanel}
        />
      </header>
      <div className="scroll-fade no-scrollbar min-h-0 overflow-y-auto overscroll-contain px-5 pt-2 pb-2.5">
        <Choices />
      </div>
      <Foot className="px-5 pb-3.5" />
    </section>
  );
}

function Choices() {
  const t = useT();
  const view = useView();
  const set = (change: Partial<View>) => changeView(change);
  return (
    <div className="flex flex-col gap-3.5">
      <fieldset className="grid min-w-0 grid-cols-2 gap-2.5">
        <legend className="sr-only">{t("view.design")}</legend>
        {designs.map((design) => (
          <button
            key={design}
            type="button"
            data-choice={`design:${design}`}
            aria-pressed={view.design === design}
            onClick={() => set({ design })}
            className="press group rounded-[14px] p-1 text-left outline-none focus-visible:outline-solid"
          >
            <span
              className={cx(
                "block overflow-hidden rounded-[12px] shadow-[0_0_0_1px_var(--color-line-strong)] transition-shadow duration-150",
                view.design === design &&
                  "shadow-[0_0_0_2px_var(--color-strom)]",
              )}
            >
              <Miniature design={design} look={view.shown} view={view} />
            </span>
            <span className="mt-1.5 block px-0.5 text-[14.5px] leading-5 font-semibold text-text">
              {t(words.design[design])}
            </span>
            <span className="block px-0.5 text-[12.5px] leading-4 text-text-2">
              {t(words.hint[design])}
            </span>
          </button>
        ))}
      </fieldset>
      <div className="flex flex-col gap-2">
        <Segments
          label={t("view.surface")}
          name="surface"
          // What is on screen, also while nobody chose.
          value={view.plain ? "plain" : "glass"}
          options={surfaces.map((value) => [value, t(words.surface[value])])}
          onChange={(surface) => set({ surface })}
        />
        <Segments
          label={t("view.look")}
          name="look"
          value={view.look}
          options={looks.map((value) => [value, t(words.look[value])])}
          onChange={(look) => set({ look })}
        />
        <Segments
          label={t("view.density")}
          name="density"
          value={view.density}
          options={densities.map((value) => [value, t(words.density[value])])}
          onChange={(density) => set({ density })}
        />
        <Segments
          label={t("view.start")}
          name="start"
          value={view.start}
          options={starts.map((value) => [value, t(words.start[value])])}
          onChange={(start) => set({ start })}
        />
        <Row label={t("view.accent")}>
          <div className="flex h-9 items-center gap-2 pointer-coarse:gap-1">
            {accents.map((accent) => (
              <button
                key={accent}
                type="button"
                data-choice={`accent:${accent}`}
                aria-pressed={view.accent === accent}
                aria-label={t(words.accent[accent])}
                title={t(words.accent[accent])}
                onClick={() => set({ accent })}
                className="press grid size-8 place-items-center rounded-full outline-none focus-visible:outline-solid pointer-coarse:size-11"
              >
                <span
                  className={cx(
                    "size-[22px] rounded-full shadow-[inset_0_1px_1px_rgb(255_255_255/0.8),inset_0_-1px_2px_rgb(0_0_0/0.35),0_0_0_1px_var(--color-line-strong)]",
                    view.accent === accent &&
                      "outline-2 outline-offset-2 outline-text",
                  )}
                  style={{ background: metal(view, accent) }}
                />
              </button>
            ))}
          </div>
        </Row>
      </div>
      <div className="flex flex-col border-t border-line pt-2">
        {(["desks", "pile", "slim"] as const).map((part) => (
          <Toggle
            key={part}
            label={t(`view.${part}` as const)}
            checked={view[part]}
            onChange={(on) => set({ [part]: on })}
          />
        ))}
      </div>
    </div>
  );
}

/** Always in sight, however low the window: the way back to standard. */
function Foot({ className }: { className: string }) {
  const t = useT();
  const { chosen } = useView();
  return (
    <div
      className={cx(
        "flex shrink-0 items-center justify-between gap-3 border-t border-line pt-3",
        className,
      )}
    >
      <p className="text-[12.5px] leading-4 text-text-2">{t("view.device")}</p>
      <Button
        size="sm"
        data-choice="reset"
        disabled={!chosen}
        onClick={() => {
          const back = resetView();
          undoToast(t("view.resetDone"), () => {
            back();
            toast(t("webTasks.undone"));
          });
        }}
      >
        {t("view.reset")}
      </Button>
    </div>
  );
}

/** A polished drop in the accent's metal. */
function metal({ design, plain, shown }: Shown, accent: Shown["accent"]) {
  // The new design's own plain accent is ink.
  if (accent === "standard" && plain && design === "glass")
    return shown === "dark" ? "#f1f2f4" : "#17181b";
  const tone =
    accent === "standard"
      ? design === "classic"
        ? "#6f9dff"
        : "#b9c8e2"
      : accentTones[accent].metal;
  return `linear-gradient(145deg, #fff, ${tone} 42%, color-mix(in oklab, ${tone} 58%, #15171b))`;
}

const Row = ({ label, children }: { label: string; children: ReactNode }) => (
  <div className="flex items-center justify-between gap-3">
    <span className="text-meta font-medium text-text-2">{label}</span>
    {children}
  </div>
);

function Segments<Value extends string>({
  label,
  name,
  value,
  options,
  onChange,
}: {
  label: string;
  name: string;
  value: Value;
  options: [Value, string][];
  onChange: (value: Value) => void;
}) {
  return (
    <fieldset className="flex min-w-0 items-center gap-3">
      <legend className="float-left w-[76px] shrink-0 text-meta font-medium text-text-2">
        {label}
      </legend>
      <div className="segmented min-w-0 flex-1">
        {options.map(([option, text]) => (
          <button
            key={option}
            type="button"
            data-choice={`${name}:${option}`}
            aria-pressed={value === option}
            onClick={() => onChange(option)}
            className="segment min-w-0 flex-1 justify-center px-1.5 outline-none focus-visible:outline-solid"
          >
            <span className="truncate">{text}</span>
          </button>
        ))}
      </div>
    </fieldset>
  );
}

const night = {
  ground: "#000000",
  deep: "#000000",
  pane: "#ffffff10",
  line: "#ffffff38",
  ink: "#f2f3f5",
  dim: "#ffffff50",
};
const paper = {
  ground: "#ffffff",
  deep: "#ffffff",
  pane: "#17181b08",
  line: "#17181b2e",
  ink: "#17181b",
  dim: "#17181b40",
};
/** Flat, both designs lie on the same white or black. */
const flat = { dark: night, light: paper };
const inks = {
  glass: {
    dark: {
      ground: "#23262d",
      deep: "#0c0d10",
      pane: "#ffffff14",
      line: "#ffffff30",
      ink: "#f2f3f5",
      dim: "#ffffff50",
    },
    light: {
      ground: "#eef1f5",
      deep: "#aab0bc",
      pane: "#ffffffb8",
      line: "#ffffff",
      ink: "#17181b",
      dim: "#17181b45",
    },
  },
  classic: {
    dark: {
      ground: "#0b0e1f",
      deep: "#04050b",
      pane: "#ffffff10",
      line: "#ffffff22",
      ink: "#f6f8fc",
      dim: "#e6ecff55",
    },
    light: {
      ground: "#ffffff",
      deep: "#c9d6fb",
      pane: "#ffffff90",
      line: "#5a6eb430",
      ink: "#37352f",
      dim: "#37352f40",
    },
  },
} satisfies Record<Design, Record<ShownLook, Record<string, string>>>;

/** The frame in small, in the light and accent that are on screen now. */
function Miniature({
  design,
  look,
  view,
}: {
  design: Design;
  look: ShownLook;
  view: Shown;
}) {
  const { plain } = view;
  const ink = plain ? flat[look] : inks[design][look];
  const tone =
    view.accent !== "standard"
      ? accentTones[view.accent].metal
      : design === "classic"
        ? "#6f9dff"
        : plain
          ? ink.ink
          : "#cfd8e6";
  const id = `mini-${design}`;
  const rows = [0, 1, 2, 3];
  return (
    <svg viewBox="0 0 132 84" aria-hidden="true" className="block w-full">
      <defs>
        <linearGradient id={`${id}-ground`} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor={ink.ground} />
          <stop offset="0.45" stopColor={ink.deep} />
          <stop offset="0.7" stopColor={ink.ground} />
          <stop offset="1" stopColor={ink.deep} />
        </linearGradient>
        <radialGradient id={`${id}-ember`} cx="0" cy="1" r="0.75">
          <stop offset="0" stopColor="#ff6a3d" stopOpacity="0.85" />
          <stop offset="1" stopColor="#d8408a" stopOpacity="0" />
        </radialGradient>
      </defs>
      <rect width="132" height="84" fill={`url(#${id}-ground)`} />
      {design === "glass" ? (
        <>
          <rect
            x="6"
            y="5"
            width="46"
            height="8"
            rx="4"
            fill={ink.pane}
            stroke={ink.line}
            strokeWidth="0.6"
          />
          <rect
            x="7.5"
            y="6.4"
            width="13"
            height="5.2"
            rx="2.6"
            fill={ink.ink}
            opacity="0.9"
          />
          <rect
            x="6"
            y="17"
            width="76"
            height="44"
            rx="5"
            fill={ink.pane}
            stroke={ink.line}
            strokeWidth="0.6"
          />
          {rows.map((row) => (
            <g key={row}>
              <circle
                cx="13"
                cy={25 + row * 9.5}
                r="1.9"
                fill="none"
                stroke={ink.dim}
              />
              <rect
                x="18"
                y={23.6 + row * 9.5}
                width={48 - row * 7}
                height="2.8"
                rx="1.4"
                fill={ink.ink}
                opacity="0.75"
              />
            </g>
          ))}
          <rect
            x="86"
            y="17"
            width="40"
            height="44"
            rx="5"
            fill={ink.pane}
            stroke={ink.line}
            strokeWidth="0.6"
          />
          <rect x="91" y="23" width="28" height="3.4" rx="1.7" fill={ink.ink} />
          <rect
            x="91"
            y="28.6"
            width="20"
            height="3.4"
            rx="1.7"
            fill={ink.ink}
          />
          <rect x="91" y="43" width="30" height="7" rx="2.6" fill={tone} />
          <rect x="91" y="52" width="30" height="4.6" rx="2.2" fill={ink.dim} />
          <rect
            x="6"
            y="65"
            width="120"
            height="14"
            rx="5"
            fill={ink.pane}
            stroke={ink.line}
            strokeWidth="0.6"
          />
          {[14, 34, 54, 74, 94].map((x) => (
            <g key={x} fill={ink.ink}>
              <rect x={x} y="67.4" width="3.4" height="3.4" rx="0.7" />
              <rect
                x={x - 0.8}
                y="71.4"
                width="5"
                height="4.6"
                rx="0.9"
                opacity="0.6"
              />
              <rect
                x={x + 5.6}
                y="73"
                width="7"
                height="1.3"
                rx="0.6"
                opacity="0.4"
              />
            </g>
          ))}
        </>
      ) : (
        <>
          {!plain && (
            <rect
              width="132"
              height="84"
              fill={`url(#${id}-ember)`}
              opacity={look === "dark" ? 1 : 0.6}
            />
          )}
          <rect width="32" height="84" fill={ink.pane} />
          <rect x="31.6" width="0.6" height="84" fill={ink.line} />
          <rect x="6" y="7" width="17" height="5" rx="1" fill={ink.ink} />
          {[18, 26, 34, 42, 50].map((y, index) => (
            <g key={y}>
              {index === 0 && (
                <rect
                  x="3.5"
                  y={y - 2.6}
                  width="25"
                  height="7.4"
                  rx="2.4"
                  fill={ink.dim}
                  opacity="0.6"
                />
              )}
              <rect
                x="7"
                y={y}
                width="2.4"
                height="2.4"
                rx="0.8"
                fill={ink.ink}
                opacity="0.7"
              />
              <rect
                x="12"
                y={y}
                width={13 - index}
                height="2.4"
                rx="1.2"
                fill={ink.ink}
                opacity="0.7"
              />
            </g>
          ))}
          <rect x="42" y="9" width="30" height="8" rx="2" fill={ink.ink} />
          {rows.map((row) => (
            <g key={row}>
              <circle
                cx="45"
                cy={29 + row * 12}
                r="2.4"
                fill="none"
                stroke={row === 1 ? tone : ink.dim}
              />
              <rect
                x="51"
                y={26.2 + row * 12}
                width={56 - row * 6}
                height="3"
                rx="1.5"
                fill={ink.ink}
                opacity="0.85"
              />
              <rect
                x="51"
                y={31 + row * 12}
                width={26 - row * 2}
                height="2"
                rx="1"
                fill={ink.dim}
              />
            </g>
          ))}
          <circle cx="10" cy="74" r="4" fill={tone} />
        </>
      )}
    </svg>
  );
}
