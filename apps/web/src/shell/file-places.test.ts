import { getSchema } from "@tiptap/core";
import { afterEach, describe, expect, it, vi } from "vitest";
import { envFileText, mayHoldKeys, parseEnvBlock } from "../keys/env";
import { blockBoundary } from "../wiki/editor/blocks";
import { documentExtensions } from "../wiki/editor/extensions";
import { claimFiles, placeOf, routeFileDrop } from "./file-places";

/**
 * A file dropped from the desktop goes to the place under the pointer, or
 * is refused with one sentence while nothing else changes. These are the
 * rules desktop follows too (see the drop table in the pull request).
 */

/** An element inside the given marked places, innermost first. */
function inside(...places: string[]) {
  return {
    value: "Unsent comment for Robin Albrecht",
    closest: (selector: string) =>
      selector === "[data-file-drop]" && places.length
        ? { getAttribute: () => places[0] }
        : null,
  } as unknown as EventTarget & { value: string };
}

function drop(target: EventTarget, files: File[]) {
  return {
    target,
    dataTransfer: { types: ["Files"], files } as unknown as DataTransfer,
    preventDefault: vi.fn(),
  };
}

const png = new File([new Uint8Array([137, 80, 78, 71])], "shot.png", {
  type: "image/png",
});
const notes = new File(["Robin Albrecht: ship Friday"], "notes.txt", {
  type: "text/plain",
});
const env = new File(["FIXTURE_KEY=example\n"], ".env");

const releases: (() => void)[] = [];
const claim = (place: string) => {
  const take = vi.fn();
  releases.push(claimFiles(place, { take }));
  return take;
};
afterEach(() => {
  for (const release of releases.splice(0)) release();
});

describe("routing a file drop", () => {
  it("gives the files to the innermost place that claimed them", () => {
    const page = claim("page");
    const transcript = claim("transcript");
    const refuse = vi.fn();

    routeFileDrop(drop(inside("transcript", "page"), [notes]), refuse);
    routeFileDrop(drop(inside("page"), [env]), refuse);

    expect(transcript).toHaveBeenCalledExactlyOnceWith([notes]);
    expect(page).toHaveBeenCalledExactlyOnceWith([env]);
    expect(refuse).not.toHaveBeenCalled();
  });

  it("refuses a drop on a task panel and leaves its typed comment alone", () => {
    const page = claim("page");
    const refuse = vi.fn();
    for (const file of [png, notes]) {
      // The task panel lies outside the page area and claims nothing.
      const comment = inside();
      const event = drop(comment, [file]);
      routeFileDrop(event, refuse);
      // The browser must not open the file in place of the app.
      expect(event.preventDefault).toHaveBeenCalled();
      expect(comment.value).toBe("Unsent comment for Robin Albrecht");
    }
    expect(refuse).toHaveBeenCalledTimes(2);
    expect(page).not.toHaveBeenCalled();
  });

  it("refuses a page nobody claimed and forgets a released claim", () => {
    const refuse = vi.fn();
    const release = claimFiles("page", { take: vi.fn() });
    release();
    routeFileDrop(drop(inside("page"), [notes]), refuse);
    expect(refuse).toHaveBeenCalledOnce();
  });

  it("leaves drags that carry no files to the page", () => {
    const refuse = vi.fn();
    const event = {
      target: inside(),
      dataTransfer: { types: ["text/plain"], files: [] },
      preventDefault: vi.fn(),
    } as unknown as DragEvent;
    routeFileDrop(event, refuse);
    expect(event.preventDefault).not.toHaveBeenCalled();
    expect(refuse).not.toHaveBeenCalled();
  });

  it("reads the place from the nearest marked element", () => {
    expect(placeOf(inside("add-keys", "page"))).toBe("add-keys");
    expect(placeOf(inside())).toBeNull();
    expect(placeOf(null)).toBeNull();
  });
});

describe("the Keys page", () => {
  it("reads a .env or text file like pasted text and refuses images", async () => {
    const names = (text: string) =>
      parseEnvBlock(text).entries.map((entry) => entry.name);
    expect(names(await envFileText(env))).toEqual(["FIXTURE_KEY"]);
    expect(
      names(
        await envFileText(
          new File(["FIXTURE_KEY=example"], "keys.txt", { type: "text/plain" }),
        ),
      ),
    ).toEqual(["FIXTURE_KEY"]);
    expect(await envFileText(png)).toBe("");
    expect(mayHoldKeys(png)).toBe(false);
    expect(mayHoldKeys(env)).toBe(true);
  });
});

describe("an image dropped into a wiki paragraph", () => {
  const schema = getSchema(documentExtensions());
  const doc = schema.nodeFromJSON({
    type: "doc",
    content: [
      { type: "paragraph", content: [{ type: "text", text: "Ticket" }] },
      { type: "paragraph", content: [{ type: "text", text: "Zweiter" }] },
    ],
  });

  it("lands between blocks, never inside a word", () => {
    // "Ticket" fills positions 1..7; its paragraph spans 0..8.
    expect(blockBoundary(doc, 3)).toBe(0);
    expect(blockBoundary(doc, 5)).toBe(8);
    expect(blockBoundary(doc, 8)).toBe(8);
  });

  it("leaves a list whole when its item may not hold an image", () => {
    const list = schema.nodeFromJSON({
      type: "doc",
      content: [
        {
          type: "bulletList",
          content: [
            {
              type: "listItem",
              content: [
                {
                  type: "paragraph",
                  content: [{ type: "text", text: "eins" }],
                },
              ],
            },
          ],
        },
      ],
    });
    // "eins" sits near the start of the only item: before the list.
    expect(blockBoundary(list, 4)).toBe(0);
  });
});
