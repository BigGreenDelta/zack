/**
 * How the app looks on one device: which design, glass or plain, light or
 * dark, how dense, which accent, where it starts and what is shown around
 * the page.
 *
 * Pure and shared. The web keeps the choices in a cookie, so the server draws
 * the right frame at once; the desktop app keeps them in its preferences and
 * follows the same rules in `view.rs`. Both run `test/view.cases.json`.
 */

/** `glass` is the frame since 0.10 (Neu), `classic` the one before it. */
export const designs = ["glass", "classic"] as const;
export const looks = ["light", "dark", "auto"] as const;
/** `plain` is flat white or flat black: nothing behind it, nothing shines through. */
export const surfaces = ["glass", "plain", "auto"] as const;
export const densities = ["compact", "standard", "airy"] as const;
export const accents = [
  "standard",
  "graphite",
  "titan",
  "copper",
  "petrol",
] as const;
export const starts = ["all", "day"] as const;

export type Design = (typeof designs)[number];
export type Look = (typeof looks)[number];
export type Surface = (typeof surfaces)[number];
export type Density = (typeof densities)[number];
export type Accent = (typeof accents)[number];
/** What `/` opens with: everybody's open tasks, or my day. */
export type StartView = (typeof starts)[number];

/** What stands around the page. Each design has its own, so a switch and back changes nothing. */
export type Frame = {
  start: StartView;
  /** The people and agents at their desks, at the foot of every page. */
  desks: boolean;
  /** The question that comes first, beside the tasks. */
  pile: boolean;
  /** Navigation as icons only. */
  slim: boolean;
};

export type View = {
  design: Design;
  look: Look;
  surface: Surface;
  density: Density;
  accent: Accent;
} & Frame;

/** Only what differs from the default, so a better default reaches everybody who did not choose. */
export type Choices = {
  design?: Design;
  look?: Look;
  surface?: Surface;
  density?: Density;
  accent?: Accent;
} & Partial<Record<Design, Partial<Frame>>>;

export const frames: Record<Design, Frame> = {
  glass: { start: "all", desks: true, pile: true, slim: false },
  classic: { start: "day", desks: false, pile: false, slim: false },
};

const defaults = {
  design: "glass",
  look: "auto",
  surface: "auto",
  density: "standard",
  accent: "standard",
} as const satisfies Omit<View, keyof Frame>;

const shared = {
  design: designs,
  look: looks,
  surface: surfaces,
  density: densities,
  accent: accents,
} as const;

/**
 * The accents, by look. `ink` colours focus, links and what is switched on,
 * `metal` tints the polished key. Muted on purpose: an accent never looks
 * like "needs you", "at work" or "blocked". `standard` is the design's own.
 */
export const accentTones: Record<
  Exclude<Accent, "standard">,
  { dark: string; light: string; metal: string }
> = {
  graphite: { dark: "#c9ccd2", light: "#3f4349", metal: "#c2c5cb" },
  titan: { dark: "#d3c6bd", light: "#65564b", metal: "#d9cbc0" },
  copper: { dark: "#d9a691", light: "#7d5140", metal: "#e2b7a3" },
  petrol: { dark: "#8fc4c8", light: "#1f5c63", metal: "#b2d3d6" },
};

/**
 * Glass or plain, once it is known whether light or dark is on screen. Whoever
 * never chose sees what each look always was: Classic in the light is plain
 * white, everything else is glass.
 */
export function shownSurface(
  { design, surface }: Pick<View, "design" | "surface">,
  shown: "light" | "dark",
): Exclude<Surface, "auto"> {
  if (surface !== "auto") return surface;
  return design === "classic" && shown === "light" ? "plain" : "glass";
}

/** Everything that applies now. */
export function viewOf(choices: Choices): View {
  const design = choices.design ?? defaults.design;
  return {
    ...defaults,
    ...pick(choices),
    ...frames[design],
    ...choices[design],
  };
}

const pick = (choices: Choices) =>
  Object.fromEntries(
    (Object.keys(shared) as (keyof typeof shared)[]).flatMap((key) =>
      choices[key] ? [[key, choices[key]]] : [],
    ),
  ) as Pick<Choices, keyof typeof shared>;

/** The choices after one change. What is back at its default is forgotten. */
export function choose(choices: Choices, change: Partial<View>): Choices {
  const design = change.design ?? choices.design ?? defaults.design;
  const next = clean({
    ...pick(choices),
    glass: choices.glass,
    classic: choices.classic,
    ...pick(change),
    [design]: { ...choices[design], ...frameOf(change) },
  });
  return next;
}

const frameOf = (value: Record<string, unknown>): Partial<Frame> => ({
  ...(starts.includes(value.start as StartView)
    ? { start: value.start as StartView }
    : {}),
  ...(typeof value.desks === "boolean" ? { desks: value.desks } : {}),
  ...(typeof value.pile === "boolean" ? { pile: value.pile } : {}),
  ...(typeof value.slim === "boolean" ? { slim: value.slim } : {}),
});

/** Keeps what is known and not the default, in a fixed order. */
function clean(value: Record<string, unknown>): Choices {
  const result: Record<string, unknown> = {};
  for (const [key, allowed] of Object.entries(shared)) {
    const chosen = value[key];
    if (
      (allowed as readonly unknown[]).includes(chosen) &&
      chosen !== defaults[key as keyof typeof defaults]
    )
      result[key] = chosen;
  }
  for (const design of designs) {
    const own = value[design];
    if (!own || typeof own !== "object") continue;
    const frame = Object.fromEntries(
      Object.entries(frameOf(own as Record<string, unknown>)).filter(
        ([key, chosen]) => chosen !== frames[design][key as keyof Frame],
      ),
    );
    if (Object.keys(frame).length) result[design] = frame;
  }
  return result as Choices;
}

/** Reads stored choices. Anything unknown, broken or from another version is left out. */
export function parseChoices(raw: string | null | undefined): Choices {
  if (!raw) return {};
  try {
    const value: unknown = JSON.parse(raw);
    return value && typeof value === "object"
      ? clean(value as Record<string, unknown>)
      : {};
  } catch {
    return {};
  }
}

/** Nothing was chosen: "Zurücksetzen" has nothing to do. */
export const isDefault = (choices: Choices) =>
  Object.keys(choices).length === 0;
