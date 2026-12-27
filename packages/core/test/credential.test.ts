import { expect, it } from "vitest";
import { scrubDraft, scrubSecrets } from "../src/credential.ts";

it("never shows the start of a credential while a text grows", () => {
  const texts = [
    "Use sk-abcdefghijklmnop now",
    "Use ghp_abcdefghijklmnop now",
    "Send Bearer abcdefghijklmnop now",
    "Set password: abcdefghijklmnop now",
    "Open postgres://name:abcdefghijklmnop@db.example/x now",
    "-----BEGIN PRIVATE KEY-----\nabcdefghijklmnop\n-----END PRIVATE KEY----- now",
  ];
  for (const text of texts) {
    for (let end = 1; end <= text.length; end++)
      expect(scrubDraft(text.slice(0, end))).not.toContain("abc");
    expect(scrubDraft(text)).toBe(scrubSecrets(text));
  }
  expect(scrubDraft("The task")).toBe("The task");
});
