import { QueryClient } from "@tanstack/react-query";
import { expect, it } from "vitest";
import { ApiError, opKey } from "../lib/api";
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

it("uses the current key for old prefix and permanent Z links", async () => {
  const client = new QueryClient();
  const task = { num: 299, key: "HOME-12", title: "Garden" };
  client.setQueryData(opKey("task.get", { id: "OLD-12" }), task);
  expect(await taskPageTitle(client, "old-12")).toBe("HOME-12 Garden");
  expect(await taskPageTitle(client, "Z-299")).toBe("HOME-12 Garden");
  expect(await taskPageTitle(client, "HOME-0")).toBe("Zack");
});

it.each([
  [new ApiError("not_found", "Missing"), "Zack"],
  [new ApiError("forbidden", "Hidden"), "Zack"],
  [new ApiError("internal", "Bad gateway"), "Z-7 Garden"],
  [new TypeError("Offline"), "Z-7 Garden"],
] as const)("sets the cached title after %s", async (error, expected) => {
  const client = new QueryClient();
  const queryKey = opKey("task.get", { id: 7 });
  client.setQueryData(queryKey, { num: 7, title: "Garden" });
  await client.prefetchQuery({
    queryKey,
    queryFn: () => Promise.reject(error),
  });
  expect(await taskPageTitle(client, "Z-7")).toBe(expected);
});
