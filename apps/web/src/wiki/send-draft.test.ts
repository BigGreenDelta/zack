import { Schema } from "@tiptap/pm/model";
import { expect, it } from "vitest";
import { sendDraft } from "./send-draft";

const schema = new Schema({
  nodes: {
    doc: { content: "paragraph+" },
    paragraph: { content: "text*" },
    text: {},
  },
});
const page = (...lines: string[]) =>
  schema.node(
    "doc",
    null,
    lines.map((line) => schema.node("paragraph", null, [schema.text(line)])),
  );
function draft() {
  const text = { current: page("First line.") };
  const title = { current: "Glazes" };
  let answer = (_: string) => {};
  const done = sendDraft(
    text,
    title,
    () =>
      new Promise<string>((resolve) => {
        answer = resolve;
      }),
  );
  return { text, title, done, answer: () => answer("sent") };
}

it("says that nothing was typed while the suggestion was sent", async () => {
  const { text, done, answer } = draft();
  // The same words again: the editor makes a new document now and then.
  text.current = page("First line.");
  answer();
  expect(await done).toEqual({ answer: "sent", typedOn: false });
});

it("notices words that were typed while the suggestion was sent", async () => {
  const { text, done, answer } = draft();
  text.current = page("First line. And more.");
  answer();
  expect((await done).typedOn).toBe(true);
});

it("notices a title that was changed while the suggestion was sent", async () => {
  const { title, done, answer } = draft();
  title.current = "Glazes ";
  answer();
  expect((await done).typedOn).toBe(true);
});
