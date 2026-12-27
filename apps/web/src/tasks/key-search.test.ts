import { expect, it } from "vitest";
import { scorePaletteItem } from "../keyboard/palette-rank";
import { phraseOf } from "../time/Line";
import type { Entry } from "../time/model";
import { exactTaskHit, taskSearchText } from "./key-search";

const task = { num: 299, key: "HOME-12" };

it.each(["hOmE-12", "Z-299", "z-299", "299"])(
  "ranks %s as an exact task hit",
  (query) => {
    const score = (hit: typeof task) =>
      scorePaletteItem(
        {
          id: String(hit.num),
          label: "Planning",
          keywords: [hit.key],
          category: exactTaskHit(hit, query) ? "id-match" : "result",
          serverMatched: true,
        },
        query,
      );
    expect(score(task)).toBeGreaterThan(score({ num: 12, key: "WORK-12" }));
  },
);

it("keeps prefixes for picker searches and time line input", () => {
  expect(taskSearchText("hOme-12")).toBe("HOME-12");
  expect(taskSearchText("oLd-12")).toBe("OLD-12");
  expect(taskSearchText("new plans")).toBe("new plans");
  const phrase = phraseOf({
    task,
    seconds: 1800,
    description: "Plant trees",
  } as Entry);
  expect(phrase).toContain(" HOME-12 Plant trees");
  expect(phrase).not.toContain("299");
});
