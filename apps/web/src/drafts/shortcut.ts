/** The editor shares its article with other forms and shortcuts. */
export function publishShortcut(
  event: KeyboardEvent,
  editor: HTMLElement | undefined,
) {
  return (
    event.key === "Enter" &&
    (event.ctrlKey || event.metaKey) &&
    !event.isComposing &&
    event.target instanceof HTMLElement &&
    (editor?.contains(event.target) ||
      event.target.hasAttribute("data-draft-title"))
  );
}
