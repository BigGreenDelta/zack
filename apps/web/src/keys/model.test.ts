import { expect, it } from "vitest";
import { type Bundle, liveBundles, nextGrantEnd } from "./model";

const grant = (until: string | null) =>
  ({
    id: until ?? "open",
    names: ["SPEECH_KEY"],
    until,
  }) as Bundle["grants"][number];
const bundle = (grants: Bundle["grants"]) =>
  ({ name: "team", grants }) as Bundle;

it("drops a grant as soon as its end has passed, before the server says so", () => {
  const now = new Date("2026-12-08T20:40:00Z");
  const [team] = liveBundles(
    [
      bundle([
        grant("2026-12-08T20:39:00Z"),
        grant("2026-12-08T20:41:00Z"),
        grant(null),
      ]),
    ],
    now,
  );
  expect(team.grants.map((g) => g.until)).toEqual([
    "2026-12-08T20:41:00Z",
    null,
  ]);
  // The page re-renders exactly when the next grant ends.
  expect(nextGrantEnd([team], now)).toBe(60_000);
  expect(nextGrantEnd([bundle([grant(null)])], now)).toBeNull();
});
