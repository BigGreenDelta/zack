import { createFileRoute } from "@tanstack/react-router";
import { installer } from "../server/cli.server";
import { publicOrigin } from "../server/http.server";

export const Route = createFileRoute("/install.ps1")({
  server: {
    handlers: { GET: ({ request }) => installer(publicOrigin(request), "ps1") },
  },
});
