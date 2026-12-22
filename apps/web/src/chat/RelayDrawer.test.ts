import { describe, expect, it } from "vitest";
import { moveDraft } from "./RelayDrawer";
import { type Channels, newestUnread, unreadCount } from "./relay";

describe("moveDraft", () => {
  it("moves a draft typed under @handle to the canonical DM", () => {
    expect(moveDraft({ "@jp": "hallo" }, "@jp", "dm:a:b")).toEqual({
      "dm:a:b": "hallo",
    });
  });

  it("keeps both drafts when the canonical DM already had one", () => {
    const next = moveDraft(
      { "@jp": "neu getippt", "dm:a:b": "von vorhin", "room:team": "x" },
      "@jp",
      "dm:a:b",
    );
    expect(next).toEqual({
      "dm:a:b": "von vorhin\n\nneu getippt",
      "room:team": "x",
    });
    expect(next["@jp"]).toBeUndefined();
  });

  it("leaves everything as it is when there is nothing to move", () => {
    const drafts = { "dm:a:b": "von vorhin" };
    expect(moveDraft(drafts, "@jp", "dm:a:b")).toBe(drafts);
    expect(moveDraft(drafts, "dm:a:b", "dm:a:b")).toBe(drafts);
  });
});

describe("unread", () => {
  const channel = (name: string, unread?: number) => ({
    channel: name,
    with: null,
    count: 3,
    latest: null,
    unread,
  });
  const directory = (...channels: Channels["channels"]): Channels => ({
    me: "a",
    channels,
    actors: [],
  });

  it("counts every conversation and opens the newest unread one", () => {
    const some = directory(
      channel("room:team"),
      channel("dm:a:b", 2),
      channel("task:12", 1),
    );
    expect(unreadCount(some)).toBe(3);
    expect(newestUnread(some)).toBe("dm:a:b");
  });

  it("stays where it was when nothing is unread or not loaded", () => {
    expect(newestUnread(directory(channel("room:team")))).toBeUndefined();
    expect(newestUnread(undefined)).toBeUndefined();
    expect(unreadCount(undefined)).toBe(0);
  });
});
