import { Usage } from "./commands.ts";

/**
 * A worker runs an agent on task text with nobody watching. The permission
 * settings of the AI tools are not a security boundary on their own, so the
 * container is: its image sets this variable, and a worker starts nowhere
 * else. Whoever builds another isolated image sets it there.
 */
export const inWorkerContainer = () =>
  process.env.ZACK_RUNNER_CONTAINER === "1";

export const workerContainerHint =
  "The background worker runs only in its container, never directly on a computer: see `zack docs get runner`, section Worker container. `zack runner remove` deletes an installed service.";

export function requireWorkerContainer() {
  if (!inWorkerContainer()) throw new Usage(workerContainerHint);
}
