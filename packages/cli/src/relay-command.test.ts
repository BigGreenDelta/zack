import { expect, it, vi } from "vitest";
import {
  type RelayMessage,
  runChatCommand,
  shouldAutoReply,
} from "./relay-command.ts";

it("answers an exact room mention by current or reserved handle", () => {
  const me = { id: "1", name: "Bird", handle: "bird", kind: "agent" as const };
  const message: RelayMessage = {
    id: "note",
    channel: "room:team",
    createdAt: "",
    replyToId: null,
    body: "Hi @robin-",
    sender: { ...me, id: "2", handle: "jay" },
    metadata: {},
    recipient: null,
    task: null,
  };
  expect(shouldAutoReply(message, { ...me, aliases: ["robin-"] })).toBe(true);
  expect(shouldAutoReply(message, { ...me, aliases: ["robin"] })).toBe(false);
  expect(
    shouldAutoReply(
      { ...message, mentionFallbacks: ["robin-"] },
      { ...me, aliases: ["robin"] },
    ),
  ).toBe(true);
  expect(shouldAutoReply(message, me)).toBe(false);
  expect(shouldAutoReply({ ...message, body: "Hi @BIRD" }, me)).toBe(true);
});

it.each(["MAX-2", "CODEX-2"])("keeps %s as a private recipient", async (to) => {
  const send = vi.fn(async (_url: unknown, init: RequestInit) => {
    const input = JSON.parse(String(init.body));
    expect(input.to).toBe(to);
    expect(input.channel).toBeUndefined();
    return Response.json({
      ok: true,
      data: {
        channel: "dm:one:two",
        sender: { id: "one" },
        recipient: { id: "two", handle: to.toLowerCase(), kind: "agent" },
      },
    });
  });
  vi.stubGlobal("fetch", send);
  try {
    await runChatCommand(["send", to, "Private"], {
      credentials: async () => ({
        url: "https://board.example.test",
        token: "example",
      }),
    });
    expect(send).toHaveBeenCalledOnce();
  } finally {
    vi.unstubAllGlobals();
  }
});
