import { useQuery } from "@tanstack/react-query";
import { useLocation } from "@tanstack/react-router";
import { useEffect } from "react";
import { useT } from "../i18n";
import { inboxWhileOpen } from "../shell/data";
import { pageScroller } from "../shell/scroller";
import { useNarrow } from "../ui/media";
import { useWanted } from "./pile-control";
import { Stack } from "./Stack";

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
      className="relative min-h-0 min-w-0 max-md:mb-2 md:h-full"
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
