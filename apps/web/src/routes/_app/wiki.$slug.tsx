import { createFileRoute, notFound } from "@tanstack/react-router";
import { ApiError } from "../../lib/api";
import { docQuery, docsQuery } from "../../wiki/actions";
import { DocPage } from "../../wiki/DocPage";
import { WikiLayout } from "../../wiki/WikiLayout";

export const Route = createFileRoute("/_app/wiki/$slug")({
  loader: async ({ context, params }) => {
    const { queryClient } = context;
    const [doc] = await Promise.all([
      queryClient.query(docQuery(params.slug)).catch((error) => {
        if (error instanceof ApiError && error.code === "not_found")
          throw notFound();
        throw error;
      }),
      queryClient.query(docsQuery),
    ]);
    return { title: doc.title };
  },
  head: ({ loaderData }) => ({
    meta: [{ title: `${loaderData?.title ?? "Wiki"} · Zack` }],
  }),
  notFoundComponent: () => (
    <WikiLayout>
      {() => (
        <div className="mx-auto max-w-[760px] px-10 pt-24 text-body text-text-2">
          Dieses Dokument gibt es nicht oder es wurde archiviert.
        </div>
      )}
    </WikiLayout>
  ),
  component: WikiDocument,
});

function WikiDocument() {
  const { slug } = Route.useParams();
  return (
    <WikiLayout current={slug}>
      {(treeButton) => <DocPage slug={slug} treeButton={treeButton} />}
    </WikiLayout>
  );
}
