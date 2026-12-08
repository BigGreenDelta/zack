import { createFileRoute } from "@tanstack/react-router";
import { docsQuery } from "../../wiki/actions";
import { WikiHome } from "../../wiki/WikiHome";
import { WikiLayout } from "../../wiki/WikiLayout";

export const Route = createFileRoute("/_app/wiki/")({
  validateSearch: (search: Record<string, unknown>): { neu?: true } =>
    search.neu === true ? { neu: true } : {},
  loader: ({ context }) => context.queryClient.query(docsQuery),
  head: () => ({ meta: [{ title: "Wiki · Zack" }] }),
  component: WikiIndex,
});

function WikiIndex() {
  const { neu } = Route.useSearch();
  return (
    <WikiLayout>
      {(treeButton) => (
        <WikiHome requested={neu === true} treeButton={treeButton} />
      )}
    </WikiLayout>
  );
}
