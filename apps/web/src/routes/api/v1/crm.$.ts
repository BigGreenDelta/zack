import { createFileRoute } from "@tanstack/react-router";
import { crm } from "../../../server/crm.server";

export const Route = createFileRoute("/api/v1/crm/$")({
  server: {
    handlers: {
      GET: ({ request, params }) => crm(request, params._splat ?? ""),
      POST: ({ request, params }) => crm(request, params._splat ?? ""),
    },
  },
});
