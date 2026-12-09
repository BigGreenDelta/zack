import { createFileRoute } from "@tanstack/react-router";
import { KeysPage } from "../../keys/KeysPage";
import { overviewQuery } from "../../keys/model";

export const Route = createFileRoute("/_app/schluessel")({
  // Names and access only; a value reaches the browser through the reveal alone.
  loader: ({ context: { queryClient } }) =>
    queryClient.query(overviewQuery).catch(() => null),
  head: () => ({ meta: [{ title: "Schlüssel · Zack" }] }),
  component: KeysPage,
});
