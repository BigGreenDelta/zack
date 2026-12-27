import { describe, expect, it } from "vitest";
import { moveDraft } from "./RelayDrawer";
import { loadThread, type Message, type Thread } from "./relay";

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

describe("loadThread", () => {
  const all = Array.from({ length: 180 }, (_, i) => ({ id: `m${i}` }));
  const ids = (from: number, to: number) =>
    all.slice(from, to).map((m) => m.id);
  const server = (unread?: string[]) => {
    const asked: (string | undefined)[] = [];
    const fetchPage = async (before?: string): Promise<Thread> => {
      asked.push(before);
      const end = before ? all.findIndex((m) => m.id === before) : all.length;
      const messages = all.slice(Math.max(0, end - 50), end) as Message[];
      return { channel: "dm:a:b", messages, unread };
    };
    return { asked, fetchPage };
  };

  it("loads back to the oldest unread message, so its mark can be read away", async () => {
    const { asked, fetchPage } = server(["m60", "m179"]);
    const thread = await loadThread(undefined, fetchPage);
    expect(thread.messages.map((m) => m.id)).toEqual(ids(30, 180));
    expect(asked).toEqual([undefined, "m130", "m80"]);
    // A refresh keeps what was loaded and asks for one page.
    asked.length = 0;
    const again = await loadThread(thread, fetchPage);
    expect(again.messages.map((m) => m.id)).toEqual(ids(30, 180));
    expect(asked).toEqual([undefined]);
  });

  it("refreshes keys even on older pages after a move", async () => {
    const { asked, fetchPage } = server();
    const previous = {
      channel: "dm:a:b",
      messages: all
        .slice(80)
        .map((m) => ({ ...m, taskKey: "OLD-1" })) as Message[],
      refreshKeys: true,
    };
    const thread = await loadThread(previous, fetchPage);
    expect(asked).toEqual([undefined, "m130"]);
    expect(thread.messages).toEqual(all.slice(80));
    expect(thread.refreshKeys).toBeUndefined();
  });

  it("stays at one page without unread messages", async () => {
    const { asked, fetchPage } = server();
    const thread = await loadThread(undefined, fetchPage);
    expect(thread.messages).toHaveLength(50);
    expect(asked).toEqual([undefined]);
  });
});
