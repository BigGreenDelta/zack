import { expect, it } from "vitest";
import {
  connectionAliases,
  connectionName,
  connectionProgram,
  harnessNames,
} from "./connection-name.ts";
import { formatAgentConnected } from "./inbox-copy.ts";

it.each([...Object.values(harnessNames), "Zack CLI"])(
  "shows new and legacy %s labels in the viewer's language",
  (program) => {
    const english = `${program} on my-laptop · studio`;
    const german = `${program} auf my-laptop · studio`;
    expect(connectionProgram(german)).toBe(program);
    expect(connectionAliases(english)).toEqual([english, german]);
    expect(connectionName(german, "en")).toBe(english);
    expect(connectionName(english, "de")).toBe(german);
    expect(connectionName(`${german} @ 123abc`, "en")).toBe(english);
    expect(connectionName(`${program} on my-laptop · default`, "de")).toBe(
      `${program} auf my-laptop`,
    );
  },
);

it.each([
  "Telegram assistant on this PC",
  "Telegram auf laptop",
  "My Codex auf laptop",
  "Claude Code on this PC",
])("keeps the custom label %s intact", (name) => {
  expect(connectionName(name, "de")).toBe(name);
  expect(connectionName(name, "en")).toBe(name);
  expect(connectionProgram(name)).toBe(name);
  expect(connectionAliases(name)).toEqual([name]);
});

it("renders a stored lost-connection notice for either viewer", () => {
  const notice = {
    kind: "lost" as const,
    client: "Claude Code auf my-laptop",
    connectionId: "c1",
    agentHandle: "demo",
    since: "2026-12-20T12:00:00Z",
  };
  expect(formatAgentConnected(notice, "en")).toContain(
    "Claude Code on my-laptop",
  );
  expect(formatAgentConnected(notice, "de")).toContain(notice.client);
});

it.each(["BÜROPC1", "Сервер٢"])(
  "recognizes Unicode computer names like %s",
  (machine) => {
    const german = `Codex auf ${machine}`;
    const english = `Codex on ${machine}`;
    expect(connectionAliases(english)).toEqual([english, german]);
    expect(connectionName(german, "en")).toBe(english);
    expect(connectionName(english, "de")).toBe(german);
  },
);

it("preserves personal names that look like program labels", () => {
  expect(connectionName("Codex on maple", "de", true)).toBe("Codex on maple");
  expect(connectionName("Codex auf maple", "en", true)).toBe("Codex auf maple");
});
