/**
 * Lets one caller through at a time, in the order they came:
 * `using _turn = await take();` holds the turn until the function ends.
 *
 * Storing a file of 50 MB takes several times its size in memory. The database
 * takes one write at a time anyway, so waiting for a turn costs no time.
 */
export function turns() {
  let last: Promise<void> = Promise.resolve();
  return async (): Promise<Disposable> => {
    const before = last;
    const { promise, resolve } = Promise.withResolvers<void>();
    last = promise;
    await before;
    return { [Symbol.dispose]: resolve };
  };
}
