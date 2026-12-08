import { createFileRoute } from "@tanstack/react-router";
import { docsQuery } from "../../wiki/actions";
import { WikiHome } from "../../wiki/WikiHome";
import { WikiLayout } from "../../wiki/WikiLayout";

export type WikiTab = "seiten" | "archiv" | "import";

export const Route = createFileRoute("/_app/wiki/")({
  validateSearch: (
    search: Record<string, unknown>,
  ): { neu?: true; tab?: WikiTab } => ({
    ...(search.neu === true ? { neu: true } : {}),
    ...(search.tab === "archiv" || search.tab === "import"
      ? { tab: search.tab }
      : {}),
  }),
  loader: ({ context }) => context.queryClient.query(docsQuery),
  head: () => ({ meta: [{ title: "Wiki · Zack" }] }),
  component: WikiIndex,
});

function WikiIndex() {
  const { neu, tab } = Route.useSearch();
  return (
    <WikiLayout>
      {() => <WikiHome requested={neu === true} tab={tab ?? "seiten"} />}
    </WikiLayout>
  );
}
