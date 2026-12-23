import { describe, expect, it } from "vitest";
import {
  accentTones,
  type Choices,
  choose,
  isDefault,
  parseChoices,
  shownSurface,
  type View,
  viewOf,
} from "../src/view.ts";
import shared from "./view.cases.json";

describe("view choices", () => {
  it.each(shared.cases)("$name", ({ stored, change, keeps, shows }) => {
    let choices: Choices = parseChoices(stored);
    if (change) choices = choose(choices, change as Partial<View>);
    expect(choices).toEqual(keeps);
    expect(viewOf(choices)).toEqual(shows);
    expect(isDefault(choices)).toBe(Object.keys(keeps).length === 0);
    // What is kept reads back as the same choices.
    expect(parseChoices(JSON.stringify(choices))).toEqual(keeps);
  });

  it.each(shared.surfaces)("$design $surface in the $shown", (row) => {
    expect(
      shownSurface(
        row as Parameters<typeof shownSurface>[0],
        row.shown as never,
      ),
    ).toBe(row.shows);
  });

  it("keeps the choices it was given as they were", () => {
    const choices: Choices = { glass: { desks: false } };
    choose(choices, { slim: true, look: "dark" });
    expect(choices).toEqual({ glass: { desks: false } });
  });

  /** Contrast of two colours, as WCAG counts it. */
  const contrast = (a: string, b: string) => {
    const light = (hex: string) => {
      const [r, g, blue] = [1, 3, 5].map((at) => {
        const value = Number.parseInt(hex.slice(at, at + 2), 16) / 255;
        return value <= 0.04045
          ? value / 12.92
          : ((value + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * blue;
    };
    const [high, low] = [light(a), light(b)].sort((x, y) => y - x);
    return (high + 0.05) / (low + 0.05);
  };

  it.each(Object.entries(accentTones))("%s reads in both looks", (_, tone) => {
    expect(contrast(tone.dark, "#26292f")).toBeGreaterThan(4.5);
    expect(contrast(tone.light, "#f7f8f9")).toBeGreaterThan(4.5);
    // The dark label on the tinted key.
    expect(contrast(tone.metal, "#0d0f14")).toBeGreaterThan(7);
  });
});
