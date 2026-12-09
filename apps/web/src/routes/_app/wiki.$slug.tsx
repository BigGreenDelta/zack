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
        <div className="mx-auto flex max-w-[680px] flex-col items-start gap-3 px-8 pt-24 text-body text-text-2">
          Diese Seite gibt es nicht (mehr). Vielleicht wurde sie archiviert oder
          umbenannt.
          <a
            href="/wiki"
            className="press rounded-full bg-fill-2 px-4 py-2 text-meta font-medium text-text outline-none hover-fine:bg-fill-3 focus-visible:outline-solid"
          >
            Zur Wiki-Startseite
          </a>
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
