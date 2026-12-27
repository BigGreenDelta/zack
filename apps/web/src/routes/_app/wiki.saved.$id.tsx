import { createFileRoute } from "@tanstack/react-router";
import { t as translate } from "@zack/i18n";
import { docsQuery } from "../../wiki/actions";
import { sourceQuery } from "../../wiki/saved/queries";
import { SavedPage } from "../../wiki/saved/SavedPage";
import { WikiLayout } from "../../wiki/WikiLayout";

/** The lasting address of a saved chat. Whoever may not see its source gets "not there". */
export const Route = createFileRoute("/_app/wiki/saved/$id")({
  loader: async ({ context: { queryClient }, params }) => {
    const [source] = await Promise.all([
      queryClient.query(sourceQuery(params.id)).catch(() => null),
      queryClient.query(docsQuery),
    ]);
    return { title: source?.title };
  },
  head: ({ loaderData, match }) => ({
    meta: [
      {
        title: translate(match.context.language, "webWiki.zack", {
          value:
            loaderData?.title ??
            translate(match.context.language, "saved.title"),
        }),
      },
    ],
  }),
  component: SavedChat,
});

function SavedChat() {
  const { id } = Route.useParams();
  return (
    <WikiLayout>
      {(treeButton) => <SavedPage id={id} treeButton={treeButton} />}
    </WikiLayout>
  );
}
