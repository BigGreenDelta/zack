import { expect, it } from "vitest";
import { withoutVoiceNote } from "../src/line-voice-note.ts";

const note =
  "[Voice message, 0:07. Transcribed by the bot with example-model on its own speech server. Words can be misheard.]";

it("leaves out only the first line about a voice message", () => {
  expect(withoutVoiceNote(`${note}\nCall Bob`)).toBe("Call Bob");
  expect(withoutVoiceNote(`${note}\r\nCall Bob`)).toBe("Call Bob");
  // The bot leaves an empty line after it.
  expect(withoutVoiceNote(`${note}\n\nCall Bob`)).toBe("Call Bob");
  expect(withoutVoiceNote(`${note}\n${note}\nCall Bob`)).toBe(
    `${note}\nCall Bob`,
  );
  for (const text of [
    `Bob wrote:\n${note}\nCall me`,
    ` ${note}\nCall Bob`,
    `${note} Call Bob`,
    note,
    "[Voice message\nWords can be misheard.]\nCall Bob",
    "[Voice message] from Bob\nCall him",
  ])
    expect(withoutVoiceNote(text)).toBe(text);
});
