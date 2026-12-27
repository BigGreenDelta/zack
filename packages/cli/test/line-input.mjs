import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";

// Print mode reads to EOF. Streaming mode stays open until the first result.
export function readPrompt(args, addition) {
  if (!args.includes("--input-format")) return readFileSync(0, "utf8");
  if (!args.includes("--replay-user-messages"))
    throw new Error("Missing replay");
  return new Promise((resolve) => {
    let first = true;
    createInterface({ input: process.stdin }).on("line", (line) => {
      const row = JSON.parse(line);
      if (first) {
        first = false;
        resolve(row.message.content);
        queueMicrotask(() =>
          console.log(JSON.stringify({ ...row, isReplay: true })),
        );
      } else addition?.(row);
    });
  });
}
