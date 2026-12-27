import { QueryClient } from "@tanstack/react-query";
import { expect, it } from "vitest";
import { opKey } from "../lib/api";
import { taskPageTitle } from "./TaskPage";

it("opens a stale panel task without waiting for another request", async () => {
  const client = new QueryClient();
  const queryKey = opKey("task.get", { id: 7 });
  client.setQueryData(queryKey, { num: 7, title: "Garden" }, { updatedAt: 1 });
  expect(await taskPageTitle(client, "Z-7")).toBe("Z-7 Garden");
  expect(client.getQueryState(queryKey)?.dataUpdatedAt).toBe(1);
  client.setQueryData(queryKey, { num: 7, title: "Orchard" });
  expect(await taskPageTitle(client, "Z-7")).toBe("Z-7 Orchard");
});
