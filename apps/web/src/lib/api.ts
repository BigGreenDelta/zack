import { QueryClient, useQueryClient } from "@tanstack/react-query";
import type {
  Envelope,
  ErrorCode,
  OpInput,
  OpName,
  OpOutput,
} from "@zack/core";
import { useEffect } from "react";

export const createQueryClient = () =>
  new QueryClient({ defaultOptions: { queries: { staleTime: 15_000 } } });

export class ApiError extends Error {
  constructor(
    public code: ErrorCode,
    message: string,
    public hint?: string,
  ) {
    super(message);
  }
}

export async function op<N extends OpName>(
  name: N,
  input: OpInput<N>,
): Promise<OpOutput<N>> {
  const response = await fetch(`/api/v1/op/${encodeURIComponent(name)}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(input),
  });
  const result: Envelope<OpOutput<N>> | null = await response
    .json()
    .catch(() => null);
  if (!result || (!response.ok && result.ok)) {
    throw new ApiError(
      "internal",
      "Die Serverantwort konnte nicht gelesen werden.",
    );
  }
  if (!result.ok)
    throw new ApiError(
      result.error.code,
      result.error.message,
      result.error.hint,
    );
  return result.data;
}

export function useLiveInvalidation() {
  const queries = useQueryClient();
  useEffect(() => {
    const stream = new EventSource("/api/v1/stream");
    const invalidate = () => {
      void queries.invalidateQueries();
    };
    stream.addEventListener("message", invalidate);
    stream.addEventListener("open", invalidate);
    return () => stream.close();
  }, [queries]);
}
