import type { Node } from "@tiptap/pm/model";

/**
 * Sends a draft that can be typed on while the answer is awaited, and says
 * whether it was: then the page must not be put back, or the words are lost.
 */
export async function sendDraft<Answer>(
  text: { readonly current: Node | null },
  title: { readonly current: string },
  send: () => Promise<Answer>,
) {
  const sent = { text: text.current, title: title.current };
  const answer = await send();
  const same =
    title.current === sent.title &&
    (text.current === sent.text ||
      (!!sent.text && !!text.current?.eq(sent.text)));
  return { answer, typedOn: !same };
}
