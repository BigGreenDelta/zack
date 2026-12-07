import { createFileRoute } from "@tanstack/react-router";
import { docsQuery } from "../../wiki/actions";
import { WikiHome } from "../../wiki/WikiHome";
import { WikiLayout } from "../../wiki/WikiLayout";

export const Route = createFileRoute("/_app/wiki/")({
  loader: ({ context }) => context.queryClient.query(docsQuery),
  head: () => ({ meta: [{ title: "Wiki · Zack" }] }),
  component: () => <WikiLayout>{() => <WikiHome />}</WikiLayout>,
});
