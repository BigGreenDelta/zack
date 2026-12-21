import { createFileRoute } from "@tanstack/react-router";
import { relay } from "../../../server/relay.server";

export const Route = createFileRoute("/api/v1/relay/$")({
  server: {
    handlers: {
      GET: ({ request, params }) => relay(request, params._splat ?? ""),
      POST: ({ request, params }) => relay(request, params._splat ?? ""),
    },
  },
});
