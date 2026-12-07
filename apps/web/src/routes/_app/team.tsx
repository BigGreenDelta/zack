import { createFileRoute } from "@tanstack/react-router";
import { PlaceholderPage } from "../../shell/PageHeader";

export const Route = createFileRoute("/_app/team")({
  component: () => <PlaceholderPage title="Team" />,
});
