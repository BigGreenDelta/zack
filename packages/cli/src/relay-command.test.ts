import { expect, it } from "vitest";
import { type RelayMessage, shouldAutoReply } from "./relay-command.ts";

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
