import { type LineUsed, modelName } from "@zack/core/line-model";
import type { Session } from "./line-state.ts";

// JSON events from the two programs.
// biome-ignore lint/suspicious/noExplicitAny: independent program versions
type Row = Record<string, any>;
type Counts = Pick<LineUsed, "in" | "cached" | "out" | "usd">;
const count = (n: unknown): number | undefined =>
  typeof n === "number" && Number.isSafeInteger(n) && n >= 0 ? n : undefined;
const money = (n: unknown) =>
  typeof n === "number" && Number.isFinite(n) && n >= 0 ? n : undefined;

function sum(rows: Counts[]) {
  const total: Counts = {};
  if (!rows.length) return total;
  for (const key of ["in", "cached", "out", "usd"] as const) {
    const n = rows.reduce((n, row) => n + (row[key] ?? NaN), 0);
    const value = key === "usd" ? money(n) : count(n);
    if (value !== undefined) total[key] = value;
  }
  return total;
}

// Cache writes are fresh input. Reads have their own column.
function tokens(usage: Row): Counts {
  const input = count(usage.input_tokens ?? usage.inputTokens);
  const write = count(
    usage.cache_creation_input_tokens ?? usage.cacheCreationInputTokens ?? 0,
  );
  return {
    in:
      input !== undefined && write !== undefined
        ? count(input + write)
        : undefined,
    cached: count(usage.cache_read_input_tokens ?? usage.cacheReadInputTokens),
    out: count(usage.output_tokens ?? usage.outputTokens),
    usd: money(usage.costUSD),
  };
}

export function turnUsage(session?: Session) {
  // An older listener may have started the conversation without saving totals.
  const before = session?.started
    ? session.total
    : { in: 0, cached: 0, out: 0 };
  const started = performance.now();
  let model: string | undefined;
  let duration: number | undefined;
  let rounds = 0;
  const results: Counts[] = [];
  // One API response can produce several assistant content blocks.
  const pending = new Map<string, Counts>();
  return {
    claude(row: Row, fresh: boolean) {
      if (row.type === "system" && row.subtype === "init")
        model = modelName.safeParse(row.model).data ?? model;
      if (
        row.type === "assistant" &&
        row.message?.usage &&
        !row.parent_tool_use_id
      ) {
        const { id, usage } = row.message;
        if (!model) model = modelName.safeParse(row.message.model).data;
        if (typeof id === "string" && id.length <= 128)
          // The assistant reports output at the start of the message.
          pending.set(id, { ...tokens(usage), out: undefined });
      }
      if (row.type !== "result") return;
      // Session totals include every earlier invocation on resume. Even
      // compaction, with zero result.usage, reports its delta here.
      const delta = row.model_usage_since_last_result;
      const entries =
        delta && typeof delta === "object" && !Array.isArray(delta)
          ? Object.entries(delta)
          : [];
      let counts: Counts;
      if (entries.length) {
        counts = sum(entries.map(([, item]) => tokens((item ?? {}) as Row)));
        if (!model && entries.length === 1)
          model = modelName.safeParse(entries[0][0]).data;
      } else {
        counts = row.usage ? tokens(row.usage) : sum([...pending.values()]);
        if (fresh && !results.length) counts.usd = money(row.total_cost_usd);
        if (
          delta &&
          !entries.length &&
          counts.in === 0 &&
          counts.cached === 0 &&
          counts.out === 0
        )
          counts.usd = 0;
      }
      duration = count(row.duration_ms);
      rounds++;
      pending.clear();
      // A later error without a report cannot erase an earlier result.
      if (Object.values(counts).some((value) => value !== undefined))
        results.push(counts);
    },
    codex(row: Row, selected?: string) {
      // Known to be zero, even if this first turn is stopped before its report.
      if (row.type === "thread.started" && session && before)
        session.total ??= before;
      if (row.type !== "turn.completed" && row.type !== "turn.failed") return;
      model = modelName.safeParse(row.model ?? selected).data;
      const usage = row.usage;
      const input = count(usage?.input_tokens);
      const cached = count(usage?.cached_input_tokens);
      const total = {
        in:
          input !== undefined && cached !== undefined
            ? count(input - cached)
            : undefined,
        cached,
        out: count(usage?.output_tokens),
      };
      if (session && usage) session.total = total;
      if (!before) return;
      const turn: Counts = {};
      for (const key of ["in", "cached", "out"] as const) {
        const now = total[key];
        const last = before[key];
        if (now !== undefined && last !== undefined)
          turn[key] = count(now - last);
      }
      results.push(turn);
    },
    read(): LineUsed {
      const ms = rounds === 1 && !pending.size ? duration : undefined;
      return {
        ...sum([...results, ...pending.values()]),
        ms: ms ?? Math.round(performance.now() - started),
        ...(model && { model }),
      };
    },
  };
}
