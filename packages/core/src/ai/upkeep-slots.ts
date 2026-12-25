let running = 0;
const waiting: (() => void)[] = [];

/**
 * How many model jobs of the nightly wiki check run at the same time:
 * `ZACK_AI_UPKEEP_PARALLEL`, a whole number above zero. Without it, or with
 * anything else, there is no limit.
 */
const slots = () => {
  const count = Number(process.env.ZACK_AI_UPKEEP_PARALLEL?.trim());
  return Number.isInteger(count) && count > 0 ? count : Infinity;
};

/**
 * Runs a job once a place is free, in the order asked. The time limit of a
 * call starts when it is sent, so a job that waits here does not use it up.
 */
export async function inUpkeepSlot<T>(job: () => Promise<T>): Promise<T> {
  // A finished job hands its place to the next one, so `running` stays.
  if (running >= slots())
    await new Promise<void>((resolve) => waiting.push(resolve));
  else running++;
  try {
    return await job();
  } finally {
    const next = waiting.shift();
    if (next) next();
    else running--;
  }
}
