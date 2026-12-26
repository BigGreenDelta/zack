import { parseNaturalDate } from "@zack/core/parse-date";
import { expect, it } from "vitest";
import { dateInTitle, extractTokens } from "./tokens";

const known = { handles: ["jonas"], projects: ["planung"] };
const read = (title: string, ignored: string[] = []) => {
  const found = dateInTitle(
    title,
    parseNaturalDate(title, {
      now: new Date("2026-12-22T09:00:00Z"),
      tz: "Europe/Berlin",
      locale: "de",
    }),
    known,
    ignored,
  );
  return found && [found.date, found.title];
};

it("takes a typed date out of the title it starts or ends", () => {
  expect(read("Steuerberater anrufen morgen")).toEqual([
    "2026-12-23",
    "Steuerberater anrufen",
  ]);
  expect(read("Call the accountant tomorrow")).toEqual([
    "2026-12-23",
    "Call the accountant",
  ]);
  expect(read("Angebot senden bis Freitag @jonas #planung")).toEqual([
    "2026-12-25",
    "Angebot senden",
  ]);
  expect(read("Montag")).toEqual(["2026-12-28", "Montag"]);
});

it("leaves a sentence whole when the date is in the middle of it", () => {
  expect(read("Release am Freitag besprechen")).toEqual([
    "2026-12-25",
    "Release am Freitag besprechen",
  ]);
  expect(read("Folien für morgen")).toEqual([
    "2026-12-23",
    "Folien für morgen",
  ]);
});

it("sets no date for the past, for a named day or once it was taken back", () => {
  expect(read("Protokoll gestern abtippen")).toBeNull();
  expect(read("Rechnung vom 12.12. prüfen")).toBeNull();
  expect(read("Notizen vom Montag aufräumen")).toBeNull();
  expect(read("Guten Morgen Post schreiben")).toBeNull();
  expect(read("Steuerberater anrufen morgen", ["morgen"])).toBeNull();
});

it("keeps side words in titles when sides are hidden", () => {
  const title = "Check the /sales page";
  expect(extractTokens(title, { ...known, sides: false })).toEqual({
    title,
    values: {},
  });
  expect(extractTokens(title, { ...known, sides: true }).values.side).toBe(
    "sales",
  );
});
