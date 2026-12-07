import { createFileRoute } from "@tanstack/react-router";
import { PlaceholderPage } from "../../shell/PageHeader";

export const Route = createFileRoute("/_app/wiki/$slug")({
  component: WikiPage,
});

function WikiPage() {
  const { slug } = Route.useParams();
  return <PlaceholderPage title={slug} />;
}
