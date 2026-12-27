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
import { t } from "@zack/i18n";
import { useEffect } from "react";
import { channelsQuery, type Thread, threadUnread } from "../chat/relay";
import { secondYes } from "../groups/second-yes";
import { documentLanguage } from "../i18n";
import { translateError } from "./errors";
import { serverOp } from "./server-op";

export const createQueryClient = () =>
  new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        // A missing task or a refused request stays that way: say so at once.
        retry: (count, error) =>
          count < 1 &&
          !(error instanceof ApiError && error.code !== "internal"),
      },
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

class TransportError extends ApiError {
  constructor(
    public reason: "offline" | "unreadable",
    message: string,
  ) {
    super("internal", message);
  }
}

const transport = createIsomorphicFn()
  .server(
    (
      name: string,
      input: unknown,
      _signal?: AbortSignal,
    ): Promise<Envelope<unknown>> => serverOp(name, input),
  )
  .client(async (name: string, input: unknown, signal?: AbortSignal) => {
    let operation = encodeURIComponent(name);
    if (name === "inbox.list") operation += `?lang=${documentLanguage()}`;
    const response = await fetch(`/api/v1/op/${operation}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(input),
      signal,
    }).catch(() => null);
    if (!response)
      throw new TransportError(
        "offline",
        // i18n-ignore: internal transport message, localized in errorText via reason
        "No connection to the server.",
      );
    const result: Envelope<unknown> | null = await response
      .json()
      .catch(() => null);
    if (!result || (!response.ok && result.ok))
      throw new TransportError(
        "unreadable",
        // i18n-ignore: internal transport message, localized in errorText via reason
        "The server's answer could not be read.",
      );
    return result;
  });

/** Calls one operation of the registry. Works in loaders (SSR) and the browser. */
export async function op<N extends OpName>(
  name: N,
  input: OpInput<N>,
  signal?: AbortSignal,
): Promise<OpOutput<N>> {
  return (await opWithEvents(name, input, signal)).data;
}

export async function opWithEvents<N extends OpName>(
  name: N,
  input: OpInput<N>,
  signal?: AbortSignal,
) {
  let result = await transport(name, input, signal);
  if (!result.ok && (await secondYes(result.error)))
    result = await transport(name, { ...input, openToEveryone: true }, signal);
  if (!result.ok)
    throw new ApiError(
      result.error.code,
      result.error.message,
      result.error.hint,
      {
        blockers: result.error.blockers,
        next: result.error.next,
        commentConflict: result.error.commentConflict,
      },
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
 * Text for an error from `op`, for people, in the language the page was
 * rendered in (or the one you pass). See `translateError`.
 */
export function errorText(error: unknown, language = documentLanguage()) {
  if (error instanceof TransportError)
    return t(
      language,
      error.reason === "offline" ? "errors.offline" : "errors.unreadable",
    );
  if (error instanceof ApiError)
    return translateError(error.code, error.message, error.hint, language);
  if (error instanceof Error)
    return translateError("internal", error.message, undefined, language);
  return translateError("internal", "", undefined, language);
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
    let work = false;
    let chat = false;
    let keys = false;
    const flush = () => {
      if (queries.isMutating() > 0) {
        timer = setTimeout(flush, 150);
        return;
      }
      timer = undefined;
      if (keys)
        queries.setQueriesData<Thread>(
          { queryKey: ["relay", "messages"] },
          (thread) => thread && { ...thread, refreshKeys: true },
        );
      // A trashed task takes its unread chat along.
      if (
        chat ||
        (work && threadUnread(queries.getQueryData(channelsQuery.queryKey)))
      )
        void queries.invalidateQueries({ queryKey: ["relay"] });
      else if (keys)
        void queries.invalidateQueries({ queryKey: ["relay", "messages"] });
      if (work) {
        void queries.invalidateQueries({ queryKey: ["op"] });
        // The 24h pulse is a plain GET, not an op: a finished agent task or a
        // new link shows up there live too.
        void queries.invalidateQueries({ queryKey: ["pulse"] });
        // Contacts read their next step from its task.
        void queries.invalidateQueries({ queryKey: ["crm"] });
      }
      work = chat = keys = false;
    };
    const schedule = () => {
      timer ??= setTimeout(flush, 80);
    };
    const stream = new EventSource("/api/v1/stream");
    stream.addEventListener("message", (event) => {
      const { entity, op, taskKeysChanged } = JSON.parse(event.data);
      if (taskKeysChanged) keys = true;
      if (entity !== "relay") work = true;
      if (
        ["relay.", "task.restore", "history.revert"].some((x) =>
          op.startsWith(x),
        )
      )
        chat = true;
      schedule();
    });
    // Connected (again): anything may have happened before.
    stream.addEventListener("open", () => {
      work = chat = true;
      schedule();
    });
    return () => {
      stream.close();
      if (timer) clearTimeout(timer);
    };
  }, [queries]);
}
