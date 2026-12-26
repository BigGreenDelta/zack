import { createFileRoute } from "@tanstack/react-router";
import { TaskPage } from "../../tasks/TaskPage";

export const Route = createFileRoute("/_app/alle_/$ref")({
  component: () => <TaskPage taskRef={Route.useParams().ref} />,
});
