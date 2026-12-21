import { createFileRoute } from "@tanstack/react-router";
import { teamSkill } from "../server/team-skills.server";

export const Route = createFileRoute("/skills/team/$")({
  server: {
    handlers: {
      GET: ({ request, params }) => teamSkill(request, params._splat ?? ""),
    },
  },
});
