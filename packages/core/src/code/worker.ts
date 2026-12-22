import { type MessagePort, parentPort } from "node:worker_threads";
import { OpError } from "../errors.ts";
import type { CodeCallReply, CodeJob } from "./contract.ts";
import { executeCode } from "./sandbox.ts";

async function run(port: MessagePort, { code, dryRun, catalog }: CodeJob) {
  const result = await executeCode(
    code,
    catalog.map(({ namespace, methods }) => ({
      namespace,
      methods: methods.map(({ name, kind }) => ({
        name,
        kind,
        async invoke(input) {
          const response = await new Promise<CodeCallReply>((resolve) => {
            port.once("message", resolve);
            port.postMessage({ operation: `${namespace}.${name}`, input });
          });
          if ("failure" in response)
            throw new OpError(response.failure.code, response.failure.message);
          return response.outcome;
        },
      })),
    })),
    dryRun,
  );
  port.postMessage({ result });
}
if (!parentPort) throw new Error("Missing execution port.");
const port = parentPort;
port.once("message", (job: CodeJob) => void run(port, job));
