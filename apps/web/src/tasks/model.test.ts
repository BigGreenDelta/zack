import { gen, property } from "@anomaly/tear/pbt";
import { propTest } from "@anomaly/tear/pbt/vitest";
import { describe, expect, it } from "vitest";
import {
  daysLeft,
  expiryPhrase,
  humanDuration,
  nextPlanDay,
  plannedLater,
} from "./model";

describe("task model helpers", () => {
  it("formats durations with explicit units instead of clock colons", () => {
    expect(humanDuration(0)).toBe("0m");
    expect(humanDuration(35)).toBe("< 1m");
    expect(humanDuration(45 * 60)).toBe("45m");
    expect(humanDuration(2 * 3600)).toBe("2h");
    expect(humanDuration(8 * 3600 + 15 * 60)).toBe("8h 15m");
    expect(humanDuration(8 * 3600 + 15 * 60)).not.toContain(":");
    expect(humanDuration(8 * 3600 + 15 * 60, "ru")).toBe("8 ч 15 мин");
  });

  it("keeps tasks planned for a later day out of today", () => {
    expect(plannedLater({ plannedOn: "2026-12-09" }, "2026-12-08")).toBe(true);
    expect(plannedLater({ plannedOn: "2026-12-08" }, "2026-12-08")).toBe(false);
    expect(plannedLater({ plannedOn: "2026-12-07" }, "2026-12-08")).toBe(false);
    expect(plannedLater({ plannedOn: null }, "2026-12-08")).toBe(false);
  });

  it("explains backlog expiry in plain German", () => {
    expect(expiryPhrase(-1, "de")).toBe("Abgelaufen");
    expect(expiryPhrase(0, "de")).toBe("Läuft heute ab");
    expect(expiryPhrase(1, "de")).toBe("Läuft morgen ab");
    expect(expiryPhrase(4, "de")).toBe("Läuft in 4 Tagen ab");
  });

  it("explains backlog expiry in plain English", () => {
    expect(expiryPhrase(0, "en")).toBe("Expires today");
    expect(expiryPhrase(1, "en")).toBe("Expires tomorrow");
    expect(expiryPhrase(4, "en")).toBe("Expires in 4 days");
  });

  it("picks Friday on Mon–Thu and Monday on Fri–Sun", () => {
    // 2026-12-08 is a Tuesday
    const tuesday = new Date("2026-12-08T12:00:00");
    expect(nextPlanDay(tuesday, "de")).toEqual({
      label: "Für Freitag einplanen",
      short: "Freitag",
      date: "2026-12-11",
    });
    expect(nextPlanDay(tuesday, "en")).toEqual({
      label: "Schedule for Friday",
      short: "Friday",
      date: "2026-12-11",
    });

    // 2026-12-11 is a Friday
    const friday = new Date("2026-12-11T12:00:00");
    expect(nextPlanDay(friday, "de")).toEqual({
      label: "Für Montag einplanen",
      short: "Montag",
      date: "2026-12-14",
    });
    expect(nextPlanDay(friday, "en")).toEqual({
      label: "Schedule for Monday",
      short: "Monday",
      date: "2026-12-14",
    });

    // 2026-12-13 is a Sunday
    const sunday = new Date("2026-12-13T12:00:00");
    expect(nextPlanDay(sunday, "de")).toEqual({
      label: "Für Montag einplanen",
      short: "Montag",
      date: "2026-12-14",
    });
  });
});

propTest(
  "counts local dates until expiry regardless of the hour",
  { seed: 42, maxRuns: 1000 },
  property(
    gen.int({ min: 0, max: 365 }),
    gen.int({ min: -1, max: 8 }),
    gen.int({ min: 0, max: 23 }),
    gen.int({ min: 0, max: 23 }),
    (day, offset, startHour, endHour) => {
      const now = new Date(2026, 0, 1 + day, startHour);
      const end = new Date(2026, 0, 1 + day + offset, endHour);
      expect(daysLeft(end.toISOString(), now)).toBe(end < now ? -1 : offset);
    },
  )
    .example([0, 0, 0, 1])
    .example([0, 1, 23, 0]),
);
