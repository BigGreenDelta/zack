import { createFileRoute, Outlet, redirect } from "@tanstack/react-router";
import { ApiError } from "../lib/api";
import { AppShell } from "../shell/AppShell";
import { shellQueries } from "../shell/data";
import { taskQuery } from "../tasks/queries";

type AppSearch = { t?: number };

/** Every signed-in page: auth guard, shell data, the `?t=12` task panel. */
export const Route = createFileRoute("/_app")({
  validateSearch: (search: Record<string, unknown>): AppSearch => {
    const t = Number(String(search.t ?? "").replace(/^Z-/i, ""));
    return Number.isInteger(t) && t > 0 ? { t } : {};
  },
  loaderDeps: ({ search }) => ({ t: search.t }),
  beforeLoad: async ({ context, location }) => {
    try {
      await context.queryClient.query({
        ...shellQueries.me,
        staleTime: Infinity,
      });
    } catch (error) {
      if (error instanceof ApiError && error.code === "unauthorized")
        throw redirect({ to: "/login", search: { next: location.href } });
      throw error;
    }
  },
  loader: async ({ context, deps }) => {
    const { queryClient } = context;
    await Promise.all([
      queryClient.query(shellQueries.actors),
      queryClient.query(shellQueries.projects),
      queryClient.query(shellQueries.inbox),
      deps.t ? queryClient.query(taskQuery(deps.t)).catch(() => null) : null,
    ]);
  },
  component: () => (
    <AppShell>
      <Outlet />
    </AppShell>
  ),
});
