import { createRouter } from "@tanstack/react-router";
import { createQueryClient } from "./lib/api";
import { routeTree } from "./routeTree.gen";

export function getRouter() {
  return createRouter({
    routeTree,
    scrollRestoration: true,
    context: { queryClient: createQueryClient() },
  });
}

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof getRouter>;
  }
}
