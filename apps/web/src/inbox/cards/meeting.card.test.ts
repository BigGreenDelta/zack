import { translator } from "@zack/i18n";
import { expect, it, vi } from "vitest";
import { reviewOptions } from "./meeting.card";

it("leads from a meeting card to its proposals before it offers to discard them", () => {
  const discard = vi.fn(async () => {});
  const options = reviewOptions(translator("de"), 3, discard);
  expect(options[0]).toMatchObject({
    tone: "primary",
    swipe: "right",
    details: true,
  });
  // Discarding is second and asks again; accepting stays in the details.
  expect(options[1]).toMatchObject({ swipe: "left", arm: true, run: discard });
  expect(options).toHaveLength(2);
});
