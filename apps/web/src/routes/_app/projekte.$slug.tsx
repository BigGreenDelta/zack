import { createFileRoute } from "@tanstack/react-router";
import { useProjects } from "../../shell/data";
import { PlaceholderPage } from "../../shell/PageHeader";

export const Route = createFileRoute("/_app/projekte/$slug")({
  component: ProjectPage,
});

function ProjectPage() {
  const { slug } = Route.useParams();
  const project = useProjects().bySlug.get(slug);
  return <PlaceholderPage title={project?.name ?? slug} />;
}
