import { createFileRoute } from "@tanstack/react-router";
import { editing } from "../../../server/editing.server";

export const Route = createFileRoute("/api/v1/editing")({
  server: {
    handlers: {
      GET: ({ request }) => editing(request),
      POST: ({ request }) => editing(request),
    },
  },
});
