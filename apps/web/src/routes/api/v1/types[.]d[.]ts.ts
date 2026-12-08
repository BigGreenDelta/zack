import { createFileRoute } from "@tanstack/react-router";
import { typesResponse } from "../../../server/code.server";

export const Route = createFileRoute("/api/v1/types.d.ts")({
  server: { handlers: { GET: () => typesResponse() } },
});
