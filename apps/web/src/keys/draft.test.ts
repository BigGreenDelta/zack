import { describe, expect, it } from "vitest";
import {
  blankDraft,
  choose,
  closeIfShown,
  type Draft,
  draftFrom,
  type Entry,
  saveDraft,
  type Target,
} from "./draft";
import type { Saved } from "./save";

/** A collection that records every write and can fail an overwrite. */
function collection(existing: string[] = []) {
  const writes: { entries: Entry[]; overwrite: boolean }[] = [];
  const state = { failOverwrite: false };
  const target: Target = {
    bundle: "personal",
    has: (name) => existing.includes(name),
    write: async (entries, overwrite) => {
      if (overwrite && state.failOverwrite) throw new Error("offline");
      writes.push({ entries, overwrite });
    },
  };
  return { target, writes, state };
}

const draft = (text: string) => draftFrom(text) as Draft;

describe("the add-keys draft", () => {
  it("saves the names and values of the draft Save was pressed on", async () => {
    const { target, writes } = collection();
    const shown = draft("FIXTURE_A=example-a\nFIXTURE_B=example-b");
    // A drop lands after Save was pressed, before the dialog shows it.
    const dropped = draft("FIXTURE_A=example-new\nFIXTURE_C=example-c");
    await saveDraft(shown, target, new Map(), "en");
    expect(writes).toEqual([
      {
        entries: [
          { name: "FIXTURE_A", credential: "example-a" },
          { name: "FIXTURE_B", credential: "example-b" },
        ],
        overwrite: false,
      },
    ]);
    expect([...dropped.values]).toEqual([
      ["FIXTURE_A", "example-new"],
      ["FIXTURE_C", "example-c"],
    ]);
  });

  it("closes after a Save only while its draft is on screen", () => {
    const pressed = draft("FIXTURE_KEY=example");
    // Ticking a name is the same draft; the Save closes it.
    expect(closeIfShown(pressed)(choose(pressed, "FIXTURE_KEY", true))).toBe(
      null,
    );
    // Closed and opened again while the Save ran: the new dialog stays.
    for (const reopened of [blankDraft(), draft("FIXTURE_KEY=example-2")])
      expect(closeIfShown(pressed)(reopened)).toBe(reopened);
    expect(closeIfShown(pressed)(null)).toBe(null);
  });

  it("writes a new drop's values after a save that stopped halfway", async () => {
    const { target, writes, state } = collection(["FIXTURE_OLD"]);
    const saved: Saved = new Map();
    state.failOverwrite = true;
    const first = choose(
      draft("FIXTURE_NEW=example-1\nFIXTURE_OLD=example-1"),
      "FIXTURE_OLD",
      true,
    );
    await expect(saveDraft(first, target, saved, "en")).rejects.toThrow(
      /offline/,
    );
    expect(writes).toHaveLength(1);
    state.failOverwrite = false;
    // The same names, dropped again with other values.
    const second = choose(
      draft("FIXTURE_NEW=example-2\nFIXTURE_OLD=example-2"),
      "FIXTURE_OLD",
      true,
    );
    await saveDraft(second, target, saved, "en");
    expect(writes.slice(1)).toEqual([
      {
        entries: [{ name: "FIXTURE_NEW", credential: "example-2" }],
        overwrite: false,
      },
      {
        entries: [{ name: "FIXTURE_OLD", credential: "example-2" }],
        overwrite: true,
      },
    ]);
    // A retry of the first draft still continues where it stopped.
    await saveDraft(first, target, saved, "en");
    expect(writes.slice(3)).toEqual([
      {
        entries: [{ name: "FIXTURE_OLD", credential: "example-1" }],
        overwrite: true,
      },
    ]);
  });
});
