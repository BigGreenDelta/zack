import { createFileRoute } from "@tanstack/react-router";
import { PlaceholderPage } from "../../shell/PageHeader";

export const Route = createFileRoute("/_app/projekte/")({
  component: () => <PlaceholderPage title="Projekte" />,
});
