import { useQueryClient } from "@tanstack/react-query";
import {
  createFileRoute,
  notFound,
  Outlet,
  redirect,
  useRouter,
} from "@tanstack/react-router";
import { useEffect, useRef } from "react";
import { UnsavedText } from "../drafts/UnsavedText";
import { hasLanguageOverride } from "../i18n";
import { ApiError } from "../lib/api";
import { renewPushOnLaunch } from "../settings/push-device";
import { type SettingsSection, settingsSearch } from "../settings/section-ids";
import { AppShell } from "../shell/AppShell";
import { areasQuery, placeArea, usePlaceVisible } from "../shell/areas";
import { shellQueries, useMe } from "../shell/data";
import { taskQuery } from "../tasks/queries";
import { taskAddress } from "../tasks/task-link";
import { openRequestsQuery, openWorkQuery } from "../team/use-desks";

type AppSearch = { t?: number | string; settings?: true | SettingsSection };

/** Every signed-in page: auth guard, shell data, the `?t=12` task panel. */
export const Route = createFileRoute("/_app")({
  validateSearch: (search: Record<string, unknown>): AppSearch => {
    const ref = String(search.t ?? "");
    const t = taskAddress(ref) ?? Number(ref);
    return {
      t:
        typeof t === "string" || (Number.isInteger(t) && t > 0) ? t : undefined,
      settings: settingsSearch(search.settings),
    };
  },
  // Signed-in pages are never served from the HTTP cache (Back after
  // signing out would show them again).
  headers: () => ({ "Cache-Control": "no-store" }),
  loaderDeps: ({ search }) => ({ t: search.t }),
  beforeLoad: async ({ context, location, matches, search }) => {
    try {
      await context.queryClient.query({
        ...shellQueries.me,
        staleTime: Infinity,
      });
      if (typeof search.t === "string")
        throw redirect({
          to: "/alle/$ref",
          params: { ref: search.t },
          search: {},
          replace: true,
        });
      const area = placeArea(location.pathname);
      const areas = await context.queryClient.query(areasQuery);
      if (area && areas.some((item) => item.id === area && !item.enabled))
        throw redirect({ to: "/" });
    } catch (error) {
      if (error instanceof ApiError && error.code === "unauthorized") {
        // An unknown address is not worth signing in for.
        if (matches.some((match) => match.routeId === "/_app/$"))
          throw notFound();
        throw redirect({ to: "/login", search: { next: location.href } });
      }
      throw error;
    }
  },
  loader: async ({ context, deps }) => {
    const { queryClient } = context;
    await Promise.all([
      queryClient.query(shellQueries.actors),
      queryClient.query(shellQueries.projects),
      // The desks under every page read the open work.
      queryClient.query(openWorkQuery).catch(() => null),
      // Every card renders complete on the first paint: what the rows only
      // point at (the agents' requests) comes with them.
      queryClient
        .query(shellQueries.inbox)
        .then((rows) =>
          rows.some((row) => row.requestId)
            ? queryClient.query(openRequestsQuery).catch(() => null)
            : null,
        ),
      deps.t ? queryClient.query(taskQuery(deps.t)).catch(() => null) : null,
    ]);
  },
  component: AppRoute,
});

function AppRoute() {
  const router = useRouter();
  const client = useQueryClient();
  const visible = usePlaceVisible()(router.state.location.pathname);
  const me = useMe();
  const preference = me.language ?? me.workspaceLanguage;
  const previous = useRef(preference);
  useEffect(() => {
    if (previous.current === preference) return;
    previous.current = preference;
    if (!hasLanguageOverride()) window.location.reload();
  }, [preference]);
  useEffect(() => {
    if (!visible) void router.navigate({ to: "/", replace: true });
  }, [router, visible]);
  useEffect(() => {
    void renewPushOnLaunch().catch(() => undefined);
  }, []);
  // A page restored from the back/forward cache may belong to a session that
  // has ended since: check it again, which sends a signed-out visitor to /login.
  useEffect(() => {
    const onShow = (event: PageTransitionEvent) => {
      if (!event.persisted) return;
      void client.invalidateQueries({
        queryKey: shellQueries.me.queryKey,
        refetchType: "none",
      });
      void router.invalidate();
    };
    window.addEventListener("pageshow", onShow);
    return () => window.removeEventListener("pageshow", onShow);
  }, [client, router]);
  return (
    <UnsavedText key={me.id} person={me.id}>
      <AppShell>{visible && <Outlet />}</AppShell>
    </UnsavedText>
  );
}
