import { createFileRoute } from "@tanstack/react-router";
import { chores } from "../../../server/chores.server";

export const Route = createFileRoute("/api/v1/chores/$")({
  server: {
    handlers: {
      POST: ({ request, params }) => chores(request, params._splat ?? ""),
    },
  },
});
