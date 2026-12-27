import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { browserWords, clearWords } from "./localWords";
import { confirmed, newestOwn, replyWords, unsent } from "./pendingComments";

class Memory {
  getItem(key: string) {
    return Reflect.get(this, key) ?? null;
  }
  setItem(key: string, value: string) {
    Reflect.set(this, key, value);
  }
  removeItem(key: string) {
    Reflect.deleteProperty(this, key);
  }
}
const entries = () =>
  Object.keys(localStorage)
    .filter((key) => key.startsWith("zack:words:") && !key.endsWith(":owner"))
    .map((key) => JSON.parse(localStorage.getItem(key) ?? ""));
const check = vi.fn(async (_target: string) => {});
const copy = vi.fn();
const open = (person = "one") => {
  const track = browserWords(person, check, copy);
  if (!track) throw new Error("Missing storage");
  return track;
};
const words = { base: "Known", mine: "Known plus more" };

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("localStorage", new Memory());
  vi.stubGlobal("window", new EventTarget());
  vi.stubGlobal("document", new EventTarget());
  const held = new Map<string, Promise<void>>();
  vi.stubGlobal("navigator", {
    locks: {
      async request(
        key: string,
        options: { ifAvailable: boolean } | ((lock: unknown) => unknown),
        callback?: (lock: unknown) => unknown,
      ) {
        const use = typeof options === "function" ? options : callback;
        if (
          typeof options !== "function" &&
          options.ifAvailable &&
          held.has(key)
        )
          return use?.(null);
        while (held.has(key)) await held.get(key);
        const lock = Promise.withResolvers<void>();
        held.set(key, lock.promise);
        try {
          await use?.({});
        } finally {
          held.delete(key);
          lock.resolve();
        }
      },
    },
  });
});
afterEach(() => {
  vi.clearAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it("coalesces keys and flushes on hide, navigation, and acknowledgement", () => {
  let mine: string | undefined = "a";
  const tab = open()("page:p", () =>
    mine === undefined ? undefined : { base: "old", mine },
  );
  tab.schedule();
  mine = "ab";
  tab.schedule();
  expect(entries()).toHaveLength(0);
  vi.advanceTimersByTime(200);
  expect(entries()[0]).toMatchObject({ mine });
  mine = "abc";
  document.dispatchEvent(new Event("visibilitychange"));
  expect(entries()[0]).toMatchObject({ mine });
  mine = "";
  window.dispatchEvent(new Event("pagehide"));
  expect(entries()[0]).toMatchObject({ mine });
  mine = undefined;
  tab.flush();
  expect(entries()).toHaveLength(0);
});

it("keeps each live tab separate and hands off just the closed comment", async () => {
  const store = open();
  const first = store("task-comment:2", () => ({ base: "", mine: "first" }));
  first.flush();
  const second = open()("task-comment:2", () => undefined);
  const apply = vi.fn();
  second.restore(apply);
  expect(apply).not.toHaveBeenCalled();
  first.close();
  await Promise.resolve();
  store("idea-comment:2", () => undefined).restore(apply);
  expect(apply).not.toHaveBeenCalled();
  let reply = "";
  const third = store("task-comment:2", () =>
    reply ? { base: "", mine: reply } : undefined,
  );
  third.restore(({ mine }) => {
    reply = mine;
  });
  expect(reply).toBe("first");
  expect(entries()).toHaveLength(1);
  reply = "";
  third.flush();
  expect(entries()).toHaveLength(0);
});

it("does not let an old tab refill the store after sign-out or an account switch", () => {
  localStorage.setItem("theme", "dark");
  const tab = open()("rules:", () => words);
  tab.flush();
  clearWords();
  const next = open()("page:x", () => words);
  tab.flush();
  expect(entries()).toHaveLength(0);
  next.flush();
  open("two");
  next.close();
  expect(entries()).toHaveLength(0);
  expect(localStorage.getItem("theme")).toBe("dark");
});

it("expires leftovers after 14 days and ignores malformed data", () => {
  open()("task:t", () => words).close();
  vi.advanceTimersByTime(14 * 86400000);
  open();
  expect(entries()).toHaveLength(0);
  open()("idea:i", () => words).close();
  const key = Object.keys(localStorage).find((key) => key.includes("idea:i"));
  localStorage.setItem(String(key), "{");
  open();
  expect(entries()).toHaveLength(0);
});

it.each(["not_found", "forbidden", "area_disabled"])(
  "offers only additions for copying when the record is gone (%s)",
  async (code) => {
    open()("contact:c", () => words).close();
    check.mockRejectedValueOnce({ code });
    open();
    await Promise.resolve();
    expect(check).toHaveBeenCalledWith("contact:c");
    expect(copy).toHaveBeenCalledWith(" plus more");
    expect(entries()).toHaveLength(0);
  },
);

it("keeps offline edits but excludes recognized credentials and refused text", () => {
  let row = words;
  const tab = open()("asset:a", () => row);
  tab.flush();
  tab.failed(new Error("Offline"));
  expect(entries()).toHaveLength(1);
  row = { ...words, mine: "password=example-only" };
  tab.flush();
  expect(entries()).toHaveLength(0);
  row = words;
  tab.flush();
  tab.failed(new Error("Possible credential in text"));
  tab.close();
  expect(entries()).toHaveLength(0);
});

it("falls back quietly when storage is unavailable or fills up", () => {
  const tab = open()("routine:r", () => words);
  vi.spyOn(localStorage, "setItem").mockImplementation(() => {
    throw new Error("Full");
  });
  expect(tab.flush()).toBeFalsy();
  vi.stubGlobal("localStorage", undefined);
  expect(browserWords("one", check, copy)).toBeUndefined();
  expect(() => tab.close()).not.toThrow();
});

it("reports denied final writes only once even after closing", () => {
  const tab = open()("task:t", () => words);
  tab.close();
  tab.failed({ code: "forbidden" });
  expect(tab.flush()).toBe(true);
  expect(copy).toHaveBeenCalledExactlyOnceWith(" plus more");
  expect(entries()).toHaveLength(0);
});

it("reuses large autosaves during typing and still keeps paused and departing edits", () => {
  const current = vi.fn(() => words);
  const tab = open()("page:p", current);
  for (let i = 0; i < 20; i++) {
    tab.schedule(true);
    vi.advanceTimersByTime(120);
    if (i === 16) tab.flush({ ...words, mine: "checkpoint" });
  }
  expect(current).not.toHaveBeenCalled();
  expect(entries()[0].mine).toBe("checkpoint");
  vi.advanceTimersByTime(1000);
  expect(entries()[0].mine).toBe(words.mine);
  for (const [target, event] of [
    [document, "visibilitychange"],
    [window, "pagehide"],
  ] as const) {
    current.mockReturnValue({ ...words, mine: event });
    tab.schedule(true);
    target.dispatchEvent(new Event(event));
    expect(entries()[0].mine).toBe(event);
  }
  current.mockReturnValue({ ...words, mine: "leaving" });
  tab.schedule(true);
  tab.close();
  expect(entries()[0].mine).toBe("leaving");
});

it("bounds the wait for a large page during a stalled save and continuous typing", () => {
  let mine = "";
  const current = vi.fn(() => ({ base: "", mine }));
  const tab = open()("page:p", current);
  for (let i = 1; i <= 100; i++) {
    mine += "x";
    tab.schedule(true);
    vi.advanceTimersByTime(100);
    if (i === 20) tab.flush({ base: "", mine });
    if (i === 20 || i === 60 || i === 100) expect(entries()[0].mine).toBe(mine);
  }
  expect(current).toHaveBeenCalledTimes(2);
  tab.schedule(true);
  tab.close();
  vi.advanceTimersByTime(4000);
  expect(current).toHaveBeenCalledTimes(3);
});

it("resumes after removing refused text but never after access is denied", () => {
  let row = { ...words, mine: "refused by the server" };
  const tab = open()("page:p", () => row);
  tab.failed(new Error("Possible secret"));
  tab.flush();
  expect(entries()).toHaveLength(0);
  row = { ...words, mine: "password=example-only" };
  tab.flush();
  expect(entries()).toHaveLength(0);
  row = words;
  tab.failed(new Error("Possible secret"), "older refused text");
  expect(entries()[0]).toMatchObject(words);
  tab.schedule();
  vi.advanceTimersByTime(200);
  expect(entries()[0]).toMatchObject(words);
  tab.failed({ code: "forbidden" });
  row = { ...words, mine: "another edit" };
  tab.close();
  expect(entries()).toHaveLength(0);
});

it("keeps the original locked at quota and clears it on confirmation", async () => {
  const store = open();
  store("task-comment:2", () => words).close();
  await Promise.resolve();
  vi.spyOn(localStorage, "setItem").mockImplementation(() => {
    throw new Error("Full");
  });
  let reply: typeof words | undefined;
  const tab = store("task-comment:2", () => reply);
  tab.restore((entry) => {
    reply = entry;
  });
  expect(reply).toMatchObject(words);
  expect(entries()).toHaveLength(1);
  await Promise.resolve();
  const apply = vi.fn();
  store("task-comment:2", () => undefined).restore(apply);
  expect(apply).not.toHaveBeenCalled();
  reply = undefined;
  tab.flush();
  tab.close();
  expect(entries()).toHaveLength(0);
});

it("retries recovery once early typing is fully acknowledged", async () => {
  const store = open();
  store("page:p", () => words).close();
  await Promise.resolve();
  let row: typeof words | undefined = { ...words, mine: "early typing" };
  const tab = store("page:p", () => row);
  tab.schedule();
  const apply = vi.fn((entry: typeof words) => {
    row = entry;
  });
  tab.restore(apply);
  tab.flush();
  expect(entries()).toHaveLength(2);
  expect(apply).not.toHaveBeenCalled();
  row = undefined;
  tab.flush();
  await vi.runAllTimersAsync();
  expect(apply).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining(words),
    true,
  );
  expect(entries()).toHaveLength(1);
  row = undefined;
  tab.flush();
  await vi.runAllTimersAsync();
  expect(entries()).toHaveLength(0);
});

it.each([true, false])(
  "waits for a closing panel's send and only recovers a failure (sent: %s)",
  async (sent) => {
    const store = open();
    const request = Promise.withResolvers<void>();
    let pending = replyWords([{ after: null, body: "ok" }], "");
    const first = store("task-comment:2", () => pending);
    first.close(request.promise);
    const verify = vi.fn(async (text: string) => text);
    const apply = vi.fn();
    store("task-comment:2", () => undefined).restore(apply, verify);
    await vi.runAllTimersAsync();
    expect(apply).not.toHaveBeenCalled();
    expect(verify).not.toHaveBeenCalled();
    if (sent) {
      pending = undefined;
      first.flush();
    }
    request.resolve();
    await vi.runAllTimersAsync();
    expect(apply).toHaveBeenCalledTimes(sent ? 0 : 1);
    expect(verify).toHaveBeenCalledTimes(sent ? 0 : 1);
    expect(entries()).toHaveLength(0);
  },
);

it("checks sends after tab close without dropping later typing", async () => {
  const at = Date.now();
  const sent = { body: "ok", after: newestOwn([], "one") };
  const first = open()("idea-comment:2", () => replyWords([sent], "next"));
  vi.advanceTimersByTime(500);
  first.close();
  await Promise.resolve();
  let reply = "";
  const next = open()("idea-comment:2", () => replyWords([], reply));
  next.restore(
    ({ mine }) => {
      reply = mine;
    },
    async (mine, sending) =>
      unsent(mine, sending, "one", [
        {
          body: "ok",
          author: "one",
          id: "first",
          createdAt: new Date(at + 20).toISOString(),
        },
      ]),
  );
  await vi.runAllTimersAsync();
  expect(reply).toBe("next");
  expect(entries()).toMatchObject([{ mine: reply, sending: [] }]);
});

function comment(at: number, author = "one") {
  return {
    id: String(at),
    body: "ok",
    author,
    createdAt: new Date(at).toISOString(),
  };
}

it.each([-120000, -2000, 2000, 120000])(
  "checks an equal reply using server time with device skew %i ms",
  (skew) => {
    const server = Date.UTC(2026, 0, 1);
    vi.setSystemTime(server + skew);
    const earlier = comment(server - 50);
    const history = [
      comment(server - 10, "two"),
      earlier,
      comment(server - 80),
    ];
    const after = newestOwn(history, "one");
    const tab = open()("task-comment:2", () =>
      replyWords([{ body: "ok", after }], ""),
    );
    tab.close();
    const [{ mine, sending }] = entries();
    expect(sending).toEqual([
      { length: 2, after: { id: earlier.id, createdAt: earlier.createdAt } },
    ]);
    expect(unsent(mine, sending, "one", history)).toBe("ok");
    expect(
      unsent(mine, sending, "one", [comment(server + 10), ...history]),
    ).toBe("");
  },
);

it("counts only one newer comment by the sender for each attempted reply", () => {
  const history = [comment(90), comment(100)];
  const send = { body: "ok", after: newestOwn(history, "one") };
  const comments = [...history, comment(120, "two"), comment(130)];
  const two = replyWords([send, send], "ok");
  if (!two) throw new Error("Missing replies");
  expect(unsent(two.mine, two.sending, "one", comments)).toBe("ok\n\nok");
  expect(
    unsent(two.mine, two.sending, "one", [...comments, comment(140)]),
  ).toBe("ok");
  expect(unsent("ok", [], "one", comments)).toBe("ok");
});

it("does not count the receipt for another equal send twice", () => {
  const first = comment(100);
  const after = newestOwn([comment(90)], "one", first);
  expect(unsent("ok", [{ length: 2, after }], "one", [first])).toBe("ok");
  const pending = [{ body: "ok", after: null }];
  confirmed(pending, "ok", first.id);
  const words = replyWords(pending, "");
  if (!words) throw new Error("Missing reply");
  expect(unsent(words.mine, words.sending, "one", [first])).toBe("ok");
  expect(unsent(words.mine, words.sending, "one", [first, comment(110)])).toBe(
    "",
  );
});

it("keeps words when history was unavailable or an older entry lacks a server marker", () => {
  const comments = [comment(100)];
  for (const after of [
    newestOwn(undefined, "one"),
    newestOwn([comment(90, "two")], "one", undefined, 1),
  ]) {
    expect(unsent("ok", [{ length: 2, after }], "one", comments)).toBe("ok");
  }
  expect(unsent("ok", [{ length: 2 }], "one", comments)).toBe("ok");
  expect(unsent("ok", [{ length: 2, after: null }], "one", [])).toBe("ok");
});
