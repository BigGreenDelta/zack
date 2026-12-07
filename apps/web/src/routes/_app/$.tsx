import { createFileRoute } from "@tanstack/react-router";
import { NotFoundPage } from "../../shell/NotFound";

/** Any address the app does not know, inside the shell. */
export const Route = createFileRoute("/_app/$")({
  head: () => ({ meta: [{ title: "Nicht gefunden · Zack" }] }),
  component: NotFoundPage,
});
