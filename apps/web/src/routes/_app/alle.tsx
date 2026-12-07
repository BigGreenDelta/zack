import { createFileRoute } from "@tanstack/react-router";
import { PlaceholderPage } from "../../shell/PageHeader";

export const Route = createFileRoute("/_app/alle")({
  component: () => <PlaceholderPage title="Alle" />,
});
