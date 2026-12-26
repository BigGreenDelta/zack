import { createFileRoute } from "@tanstack/react-router";
import { TaskPage } from "../../tasks/TaskPage";

export const Route = createFileRoute("/_app/t/$ref")({
  component: () => <TaskPage taskRef={Route.useParams().ref} />,
});
