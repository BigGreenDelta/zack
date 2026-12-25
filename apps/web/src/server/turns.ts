/**
 * Lets `atOnce` callers through at a time, in the order they came:
 * `using _turn = await take();` holds the turn until the function ends.
 */
export function turns(atOnce = 1) {
  const waiting: (() => void)[] = [];
  let free = atOnce;
  return async (): Promise<Disposable> => {
    if (free) free--;
    else await new Promise<void>((resolve) => waiting.push(resolve));
    return {
      [Symbol.dispose]() {
        const next = waiting.shift();
        if (next) next();
        else free++;
      },
    };
  };
}

/** A file up to this size costs little memory and never waits. */
const small = 1024 * 1024;
const takeTurn = turns();
const takePlace = turns(4);

/**
 * Between the server and the database a file of 50 MB takes several times its
 * size in memory, on both sides, whether it is stored or read. So one large
 * file moves at a time, uploads and downloads together.
 */
export const fileTurn = async (size: number) =>
  size > small ? takeTurn() : undefined;

/**
 * An upload is in memory as a whole before its turn comes. A few large ones
 * are received at a time; the others wait with their body still unread.
 */
export const uploadPlace = async (request: Request) => {
  // Without a length (chunked) it may be large.
  const length = request.headers.get("content-length");
  return length && Number(length) <= small ? undefined : takePlace();
};
