import { promptWaiting } from "@zack/core/inbox-copy";
import { translator } from "@zack/i18n";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { formatDay } from "../asse/model";
import { dayLabel } from "../history/HistoryFeed";
import { linkedOutcome } from "../inbox/cards/request.card";
import { until } from "../keys/model";
import { when } from "../meetings/parts";
import { clockTime } from "../projects/time";
import { readerZone } from "./zone";

// A person in New York, on a server that counts its days in Berlin.
const { getCookie } = vi.hoisted(() => ({ getCookie: vi.fn() }));
vi.mock("@tanstack/react-start/server", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-start/server")>()),
  getCookie,
}));
beforeEach(() => {
  vi.stubEnv("TZ", "America/New_York");
  getCookie.mockReturnValue("America/New_York");
});
afterEach(() => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});

const at = "2026-12-07T23:30:00Z"; // 18:30 in New York, 00:30 on 8 December in Berlin

it("shows an answered request in the reader's time zone", () => {
  const shown = linkedOutcome(
    {
      state: "answered",
      answeredAt: at,
      answeredBy: "mara",
      decision: "denied",
      deadline: at,
      question: {},
    } as never,
    translator("en"),
    "en",
  );
  expect(shown.status).toContain("07/12/2026, 18:30");
});

it("shows the history on the reader's clock", () => {
  expect(clockTime("2026-12-07 23:30:00.75+00", "en")).toBe("18:30");
});

it("groups the history by the reader's day", () => {
  const label = (day: string) => dayLabel(day, new Date(at), "en");
  expect(label("2026-12-07")).toBe("Today");
  expect(label("2026-12-06")).toBe("Yesterday");
});

it("shows a meeting on the reader's clock and day", () => {
  // The server's own clock is on another day than the reader's.
  vi.stubEnv("TZ", "Asia/Tokyo");
  expect(when("2025-12-07 23:30:00+00", "en")).toBe("Sun, 7 Dec 2025, 18:30");
});

it("shows when a key ends on the reader's clock and day", () => {
  expect(until(at, new Date("2026-12-07T20:00:00Z"), "en")).toBe("18:30");
  expect(until(at, new Date("2026-12-08T12:00:00Z"), "en")).toContain("7 Dec");
});

it("moves a moment to the reader's day and leaves a plain day alone", () => {
  expect(formatDay(at, "en")).toBe("7 Dec 2026");
  expect(formatDay("2026-12-08", "en")).toBe("8 Dec 2026");
});

it("words a waiting terminal in the reader's zone, a push in the workspace's", () => {
  const prompt = {
    harness: "claude",
    machine: "workbench",
    cwd: "/srv/kiln",
    label: "Approval needed",
    since: at,
  } as never;
  vi.stubEnv("ZACK_TZ", "Asia/Tokyo");
  expect(promptWaiting(prompt, "en")).toContain("08:30");
  vi.stubGlobal("window", {});
  expect(promptWaiting(prompt, "en")).toContain("18:30");
});

it("falls back to the workspace's zone without a usable cookie", () => {
  vi.stubEnv("ZACK_TZ", "Asia/Tokyo");
  expect(readerZone()).toBe("America/New_York");
  getCookie.mockReturnValue(undefined);
  expect(readerZone()).toBe("Asia/Tokyo");
  getCookie.mockReturnValue("Nowhere/Land");
  expect(readerZone()).toBe("Asia/Tokyo");
});
