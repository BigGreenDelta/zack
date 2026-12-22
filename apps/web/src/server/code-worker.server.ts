import { Worker } from "node:worker_threads";
import workerSource from "virtual:zack-code-worker";
import { normalizeOpError, OpError } from "@zack/core";
import {
  type CodeCallReply,
  type CodeJob,
  type CodeMethod,
  type CodeProvider,
  type CodeResult,
  codeLimits,
  codeTimeout,
} from "@zack/core/code";

let active = 0;

function startWorker() {
  return new Worker(workerSource, {
    eval: true,
    env: {},
    argv: [],
    execArgv: [],
    resourceLimits: {
      maxOldGenerationSizeMb: 48,
      maxYoungGenerationSizeMb: 16,
    },
  });
}

/** How long a started sandbox waits for the next program. */
const spareMs = 60_000;
let spare: Worker | undefined;
let spareTimer: ReturnType<typeof setTimeout> | undefined;

/**
 * Loading the sandbox's two WebAssembly modules takes longer than most
 * programs run. Agents send programs in bursts, so after one the next
 * sandbox already starts. Each still runs one program and is thrown away.
 */
function startSpare() {
  if (spare) return;
  const worker = startWorker();
  const forget = () => {
    if (spare === worker) spare = undefined;
  };
  worker.once("error", forget);
  worker.once("exit", forget);
  worker.unref();
  spare = worker;
  spareTimer = setTimeout(() => {
    forget();
    void worker.terminate();
  }, spareMs);
  spareTimer.unref();
}

function takeWorker() {
  const worker = spare ?? startWorker();
  clearTimeout(spareTimer);
  spare = undefined;
  worker.ref();
  return worker;
}

export async function executeInWorker(
  code: string,
  providers: CodeProvider[],
  dryRun: boolean,
): Promise<CodeResult> {
  if (Buffer.byteLength(code) > codeLimits.source)
    return {
      output: [],
      // i18n-ignore: stable agent or HTTP protocol text
      error: { code: "limit", message: "Program exceeds 16 KiB." },
    };
  if (active >= codeLimits.concurrent)
    return {
      output: [],
      error: {
        code: "limit",
        // i18n-ignore: stable agent or HTTP protocol text
        message: "Code execution is busy. Retry shortly.",
      },
    };

  const operations = new Map<string, CodeMethod>();
  const catalog = providers.map(({ namespace, methods }) => ({
    namespace,
    methods: methods.map((method) => {
      const key = `${namespace}.${method.name}`;
      if (operations.has(key))
        throw new Error("Duplicate code provider method.");
      operations.set(key, method);
      return { name: method.name, kind: method.kind };
    }),
  }));
  const expiresAt = performance.now() + codeLimits.wall;
  const worker = takeWorker();
  active++;
  const controller = new AbortController();
  const completed: NonNullable<CodeResult["completed"]> = [];
  let inFlight: Promise<void> | undefined;
  let operationInFlight: string | undefined;
  let writeStarted = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const failure = (message: string): CodeResult => ({
    output: [],
    completed,
    error: { code: "internal", message },
  });
  try {
    return await new Promise<CodeResult>((resolve) => {
      timer = setTimeout(
        () => {
          controller.abort();
          const operation = operationInFlight;
          resolve({
            output: [],
            completed: [...completed],
            error: {
              code: writeStarted ? "unsettled" : "limit",
              message: writeStarted
                ? // i18n-ignore: stable agent or HTTP protocol text
                  "An operation exceeded the program deadline. Check Zack before retrying."
                : codeTimeout,
              operation,
              mayCommit: writeStarted ? true : undefined,
            },
          });
        },
        Math.max(0, expiresAt - performance.now()),
      );
      // i18n-ignore: stable agent or HTTP protocol text
      worker.once("error", () => resolve(failure("Code sandbox failed.")));
      // i18n-ignore: stable agent or HTTP protocol text
      worker.once("exit", () => resolve(failure("Code sandbox exited early.")));
      worker.on(
        "message",
        (
          message:
            | { result: CodeResult }
            | { operation: string; input: unknown },
        ) => {
          if (controller.signal.aborted) return;
          if ("result" in message) {
            const result = message.result;
            if (result.error || result.nextWrite)
              result.completed = [...completed];
            resolve(result);
            return;
          }
          const { operation, input } = message;
          const method = operations.get(operation);
          if (!method || inFlight || (dryRun && method.kind !== "read")) {
            // i18n-ignore: stable agent or HTTP protocol text
            resolve(failure("Code sandbox requested an invalid operation."));
            return;
          }
          if (completed.length >= codeLimits.calls) {
            resolve(
              // i18n-ignore: stable agent or HTTP protocol text
              failure(`Program exceeds ${codeLimits.calls} operation calls.`),
            );
            return;
          }
          operationInFlight = operation;
          const dispatch = async (): Promise<CodeCallReply> => {
            try {
              controller.signal.throwIfAborted();
              const outcome = await method.invoke(input, {
                signal: controller.signal,
                expiresAt,
                onWriteStart: () => {
                  writeStarted = true;
                },
              });
              completed.push({ operation, events: outcome.events });
              // Constrain the payload before copying it into the worker.
              const data = JSON.stringify(outcome.data ?? null);
              if (Buffer.byteLength(data) > codeLimits.reply)
                throw new OpError(
                  "validation",
                  // i18n-ignore: stable agent or HTTP protocol text
                  "Operation response exceeds 512 KiB. Narrow the query.",
                );
              return {
                outcome: { data: JSON.parse(data), events: outcome.events },
              };
            } catch (error) {
              const { code, message } = normalizeOpError(error);
              return { failure: { code, message: message.slice(0, 512) } };
            }
          };
          inFlight = dispatch().then((reply) => {
            inFlight = undefined;
            operationInFlight = undefined;
            writeStarted = false;
            if (!controller.signal.aborted) worker.postMessage(reply);
          });
        },
      );
      worker.postMessage({ code, dryRun, catalog } satisfies CodeJob);
    });
  } finally {
    controller.abort();
    clearTimeout(timer);
    // A canceled lock waiter cannot enter a handler. Only retain a slot for
    // an already-started write whose effects may still be settling.
    const unsettledWrite = writeStarted ? inFlight : undefined;
    await Promise.allSettled([worker.terminate()]);
    startSpare();
    if (unsettledWrite) void unsettledWrite.finally(() => active--);
    else active--;
  }
}
