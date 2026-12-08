import {
  QueryClient,
  queryOptions,
  useQueryClient,
} from "@tanstack/react-query";
import { createIsomorphicFn } from "@tanstack/react-start";
import type {
  Envelope,
  ErrorCode,
  ErrorDetails,
  OpInput,
  OpName,
  OpOutput,
} from "@zack/core";
import { useEffect } from "react";
import { serverOp } from "./server-op";

export const createQueryClient = () =>
  new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, retry: 1 },
      mutations: { retry: 0 },
    },
  });

export class ApiError extends Error {
  constructor(
    public code: ErrorCode,
    message: string,
    public hint?: string,
    public details?: ErrorDetails,
  ) {
    super(message);
  }
}

const transport = createIsomorphicFn()
  .server(
    (name: string, input: unknown): Promise<Envelope<unknown>> =>
      serverOp(name, input),
  )
  .client(async (name: string, input: unknown) => {
    const response = await fetch(`/api/v1/op/${encodeURIComponent(name)}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(input),
    }).catch(() => null);
    if (!response)
      return {
        ok: false,
        error: { code: "internal", message: "Keine Verbindung zum Server." },
      } satisfies Envelope<unknown>;
    const result: Envelope<unknown> | null = await response
      .json()
      .catch(() => null);
    if (!result || (!response.ok && result.ok))
      return {
        ok: false,
        error: {
          code: "internal",
          message: "Die Serverantwort konnte nicht gelesen werden.",
        },
      } satisfies Envelope<unknown>;
    return result;
  });

/** Calls one operation of the registry. Works in loaders (SSR) and the browser. */
export async function op<N extends OpName>(
  name: N,
  input: OpInput<N>,
): Promise<OpOutput<N>> {
  return (await opWithEvents(name, input)).data;
}

export async function opWithEvents<N extends OpName>(
  name: N,
  input: OpInput<N>,
) {
  const result = await transport(name, input);
  if (!result.ok)
    throw new ApiError(
      result.error.code,
      result.error.message,
      result.error.hint,
      { blockers: result.error.blockers, next: result.error.next },
    );
  return { data: result.data as OpOutput<N>, events: result.events ?? [] };
}

export const opKey = <N extends OpName>(name: N, input?: OpInput<N>) =>
  input === undefined
    ? (["op", name] as const)
    : (["op", name, input] as const);

export const opQuery = <N extends OpName>(name: N, input: OpInput<N>) =>
  queryOptions({
    queryKey: opKey(name, input),
    queryFn: () => op(name, input),
  });

/**
 * German text for an error from `op`. The server answers in English; the
 * text-limit messages it uses are translated, anything else is shown as sent.
 */
export function errorText(error: unknown) {
  if (!(error instanceof ApiError)) return "Etwas ist schiefgelaufen.";
  const long = /^Too long: (\d+)\/(\d+)\b/.exec(error.message);
  if (long) return `Zu lang: ${long[1]}/${long[2]} Zeichen. Bitte kürzen.`;
  const prose =
    /^Too many prose (paragraphs|sentences): (\d+) \(limit (\d+)\)/.exec(
      error.message,
    );
  if (prose)
    return `Zu viel Fließtext: ${prose[2]}/${prose[3]} ${prose[1] === "paragraphs" ? "Absätze" : "Sätze"}.`;
  if (error.code === "unauthorized") return "Bitte neu anmelden.";
  return error.message;
}

/**
 * Refetches active queries when the server reports a change. Events are
 * batched, and held back while a local mutation is in flight so an optimistic
 * state is not overwritten by a half-applied refetch.
 */
export function useLiveInvalidation() {
  const queries = useQueryClient();
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const flush = () => {
      if (queries.isMutating() > 0) {
        timer = setTimeout(flush, 150);
        return;
      }
      timer = undefined;
      void queries.invalidateQueries({ queryKey: ["op"] });
    };
    const schedule = () => {
      timer ??= setTimeout(flush, 80);
    };
    const stream = new EventSource("/api/v1/stream");
    stream.addEventListener("message", schedule);
    stream.addEventListener("open", schedule);
    return () => {
      stream.close();
      if (timer) clearTimeout(timer);
    };
  }, [queries]);
}
