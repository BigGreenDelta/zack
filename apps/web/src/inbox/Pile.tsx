import { useQuery } from "@tanstack/react-query";
import { useLocation, useNavigate } from "@tanstack/react-router";
import { useEffect } from "react";
import { useT } from "../i18n";
import { useView } from "../settings/view";
import { inboxWhileOpen, useInboxCount } from "../shell/data";
import { pageScroller } from "../shell/scroller";
import { useNarrow } from "../ui/media";
import { bringUp, useWanted } from "./pile-control";
import { Stack } from "./Stack";

/**
 * Whether the pile lies beside this page: on the start and beside a project's
 * tasks while something waits, unless the person switched it off. A page that
 * needs its width (a project's timeline) keeps it.
 */
export function usePileBeside() {
  const { pile, design } = useView();
  const phone = useNarrow();
  const waiting = useInboxCount() > 0;
  const place = useLocation({
    select: ({ pathname, search }) =>
      pathname === "/"
        ? // On a phone it comes first on the start and nowhere else: my day and
          // one person's tasks are what was asked for there.
          "heute" in search || "wer" in search
          ? "narrowed"
          : "start"
        : /^\/projekte(\/[^/]+)?$/.test(pathname) && !("tab" in search)
          ? "project"
          : null,
  });
  if (!pile) return false;
  if (place === "start") return design === "glass" || !phone || waiting;
  return !phone && (place === "narrowed" || (place === "project" && waiting));
}

/** Whether the pile is on screen: beside the page, or as the new design's Inbox. */
export function usePileShown() {
  const beside = usePileBeside();
  const { design } = useView();
  const inbox = useLocation({
    select: ({ pathname }) => pathname === "/inbox",
  });
  return beside || (design === "glass" && inbox);
}

/**
 * Lays a request's card on top, and goes where it lies if it is not here:
 * the start, or the Inbox for whoever put the pile away. `here` says so for
 * a page that shows the pile itself (the team room).
 */
export function useBringUp(here?: boolean) {
  const shown = usePileShown();
  const { pile } = useView();
  const navigate = useNavigate();
  return (request: string) => {
    bringUp(request);
    if (!(here ?? shown))
      void navigate({ to: pile ? "/" : "/inbox", search: {} });
  };
}

/**
 * What waits for you, beside the tasks: one card, one question. It stays the
 * same pile from page to page, so its order and Z hold. On its own address
 * (`/inbox`) `r` names the card a link opens.
 */
export function Pile() {
  const t = useT();
  const { data: items = [] } = useQuery(inboxWhileOpen);
  const path = useLocation({ select: ({ pathname }) => pathname });
  const request = useLocation({
    select: ({ pathname, search }) =>
      pathname === "/inbox" ? (search as { r?: string }).r : undefined,
  });
  const phone = useNarrow();
  const wanted = useWanted();
  // Pressed in the list below, its card is up here.
  useEffect(() => {
    if (phone && (request || wanted)) pageScroller()?.scrollTo({ top: 0 });
  }, [phone, request, wanted]);
  return (
    <section
      aria-label={t("desks.questions")}
      className="relative min-h-0 min-w-0 max-md:mb-2 md:h-full classic:max-md:mx-3.5 classic:max-md:mt-3 classic:md:py-4 classic:md:pr-4"
    >
      <Stack
        items={items}
        focus={request}
        beside={path !== "/inbox" && path !== "/team"}
        expanded={path === "/inbox"}
        // A project's page switches its tabs with them.
        numbers={!path.startsWith("/projekte/")}
      />
    </section>
  );
}
