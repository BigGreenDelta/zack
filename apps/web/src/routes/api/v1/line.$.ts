import { createFileRoute } from "@tanstack/react-router";
import { line } from "../../../server/line.server";

export const Route = createFileRoute("/api/v1/line/$")({
  server: {
    handlers: {
      GET: ({ request, params }) => line(request, params._splat ?? ""),
      POST: ({ request, params }) => line(request, params._splat ?? ""),
    },
  },
});
