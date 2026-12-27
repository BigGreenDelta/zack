import { createFileRoute } from "@tanstack/react-router";
import { TaskPage, taskPageTitle } from "../../tasks/TaskPage";

export const Route = createFileRoute("/_app/alle_/$ref")({
  loader: ({ context, params }) =>
    taskPageTitle(context.queryClient, params.ref),
  head: ({ loaderData }) => ({ meta: [{ title: loaderData }] }),
  component: () => <TaskPage taskRef={Route.useParams().ref} />,
});
