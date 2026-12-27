import { expect, it } from "vitest";
import { claudeSteps, codexSteps } from "./line-steps.ts";

function spoken(text: string) {
  return codexSteps({
    type: "item.completed",
    item: { type: "agent_message", text },
  })[0]?.text;
}

it("keeps prose intact and hides credentials in speech", () => {
  expect(spoken("Token: a basic word. The password: field is here.")).toBe(
    "Token: a basic word. The password: field is here.",
  );
  expect(spoken("Visit https://u:p@example.invalid with sk-example")).toBe(
    "Visit https://***@example.invalid with ***",
  );
  expect(spoken("ssh://user@example.invalid")).toBe(
    "ssh://user@example.invalid",
  );
  expect(spoken("Key -----BEGIN PRIVATE KEY----- sample")).toBe("Key ***");
});

it("still masks assignments in tool previews", () => {
  for (const [name, input] of [
    ["Bash", { command: "token=sample" }],
    ["WebSearch", { query: "token: sample" }],
    ["WebFetch", { url: "https://example.invalid/?token=sample" }],
  ]) {
    const steps = claudeSteps({
      type: "assistant",
      message: { content: [{ type: "tool_use", name, input }] },
    });
    expect(steps[0].text).toContain("***");
  }
});

function command(value: string) {
  return codexSteps({
    type: "item.started",
    item: { type: "command_execution", command: value },
  })[0].text;
}

it("never previews the command that writes a question list", () => {
  expect(
    command(
      `node -e 'const prompt = "private ${"x".repeat(600)}"; write("questions.json", prompt)'`,
    ),
  ).toBe("");
});

it("shows the command inside a shell wrapper", () => {
  expect(command("/usr/bin/bash -lc 'rg --files'")).toBe("rg --files");
  expect(command('sh -c "echo ok"')).toBe("echo ok");
  expect(command("git status")).toBe("git status");
});

it.each([
  "curl -sSu user:SAMPLE",
  "curl -b 'sid=SAMPLE'",
  "curl https://example.invalid/?key=SAMPLE",
  "curl https://example.invalid/?sig=SAMPLE",
  "mysqldump -pSAMPLE",
  "mysqladmin -pSAMPLE",
  "podman login -p SAMPLE",
  "redis-cli -a SAMPLE",
  "7z -pSAMPLE",
  "openssl enc -k SAMPLE",
  "ENCRYPTION_KEY=SAMPLE",
  "KEY=SAMPLE",
  "--session SAMPLE",
  "echo SAMPLE | docker login --password-stdin",
])("masks credentials in %s", (value) => {
  expect(command(value)).not.toContain("SAMPLE");
});

it("hides credentials in commands before clipping", () => {
  for (const prefix of [
    "curl -u user:",
    "sshpass -p ",
    "--access-token ",
    "--client-secret ",
    "--passphrase ",
    "--private-key ",
    "--api_key ",
    "Cookie: sid=",
    String.raw`{\"password\":\"`,
    "PASS=",
    "DB_PASS=",
    "SESSION_KEY=",
    "mysql -p",
    "docker login -p ",
    "glpat-",
    "hf_",
    "npm_",
    "xapp-",
    "eyJhbGciOiJub25lIn0.eyJ0ZXN0IjoxfQ.",
  ]) {
    expect(command(`${prefix}SAMPLE`), prefix).toContain("***");
    expect(command(`${prefix}SAMPLE`), prefix).not.toContain("SAMPLE");
  }
  expect(command("db://user:sa/mple@example.invalid")).toBe(
    "db://***@example.invalid",
  );
});

it("keeps known inbox paths and file manifests out of later previews", () => {
  const path = ".telegram-inbox/42/20250101-010203-private.pdf";
  expect(command(`cat ${path}`)).toBe("");
  expect(command("node -e 'write(\"send.json\", private)'")).toBe("");
  expect(spoken(`Opening ${path}`)).toBeUndefined();
  expect(
    codexSteps({
      type: "item.completed",
      item: { type: "file_change", changes: [{ path }] },
    }),
  ).toEqual([{ name: "Edit", text: "" }]);
});
