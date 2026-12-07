import { createFileRoute } from "@tanstack/react-router";
import { PlaceholderPage } from "../../shell/PageHeader";

export const Route = createFileRoute("/_app/agents")({
  component: () => <PlaceholderPage title="Agents" />,
});
