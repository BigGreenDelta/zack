import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { opKey } from "../lib/api";
import { useActors } from "../shell/data";
import { aliasesQuery } from "./handles";

const ai = {
  id: "ai",
  name: "Zack AI",
  kind: "agent",
  handle: "zack-ai-2",
  ownerId: null,
};
const owned = { ...ai, id: "other", handle: "zack-ai", ownerId: "anna" };
function Check() {
  const { list, agents, byId, byHandle } = useActors();
  expect(list).toEqual([owned]);
  expect(agents).toEqual([owned]);
  expect(byId.get(ai.id)).toEqual(ai);
  expect(byHandle.get("zack-ki")).toEqual(ai);
  expect(byHandle.get("zack-ai")).toEqual(owned);
  return null;
}
it("keeps signatures and aliases resolvable without seating or offering the author", () => {
  const client = new QueryClient();
  client.setQueryData(opKey("actor.list", {}), [ai, owned]);
  client.setQueryData(aliasesQuery.queryKey, [
    { handle: "zack-ki", agentId: ai.id },
  ]);
  renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Check />
    </QueryClientProvider>,
  );
});
