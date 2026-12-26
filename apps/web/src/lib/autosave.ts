/** Save after a short pause, or two seconds from the first unsaved key.
 * The editor serializes writes and cancels both clocks on a manual save. */
export function autosave() {
  let pause: ReturnType<typeof setTimeout> | undefined;
  let deadline: ReturnType<typeof setTimeout> | undefined;
  const cancel = () => {
    clearTimeout(pause);
    clearTimeout(deadline);
    deadline = undefined;
  };
  return {
    cancel,
    schedule(save: () => void) {
      const flush = () => {
        cancel();
        save();
      };
      clearTimeout(pause);
      pause = setTimeout(flush, 700);
      deadline ??= setTimeout(flush, 2000);
    },
  };
}
