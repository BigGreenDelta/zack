/** Let ordinary Enter and IME confirmation reach the Markdown editor. */
export function createShortcut(
  event: Pick<
    KeyboardEvent,
    "key" | "ctrlKey" | "metaKey" | "isComposing" | "keyCode"
  >,
) {
  return (
    event.key === "Enter" &&
    (event.ctrlKey || event.metaKey) &&
    !event.isComposing &&
    event.keyCode !== 229
  );
}
