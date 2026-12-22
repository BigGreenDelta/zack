import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { useT } from "../i18n";
import { part } from "../lib/part";
import { toast } from "../ui/Toast";
import { channelsQuery } from "./relay";

const Drawer = part(() => import("./RelayDrawer").then((m) => m.Drawer));

/**
 * The app has no chat of its own. A message someone sent over the relay
 * (`zack chat`) still reaches its person: a line says who wrote, and it, like
 * the link in a push notification (`#chat=<channel>`), opens the thread so it
 * can be read and answered.
 */
export function MessageLink() {
  const t = useT();
  const [channel, setChannel] = useState<string | null>(null);
  useEffect(() => {
    const read = () => {
      const match = /^#chat=(.+)$/.exec(window.location.hash);
      if (!match) return;
      setChannel(decodeURIComponent(match[1]));
      history.replaceState(
        null,
        "",
        window.location.pathname + window.location.search,
      );
    };
    read();
    window.addEventListener("hashchange", read);
    return () => window.removeEventListener("hashchange", read);
  }, []);
  // Quiet: a failed read only means no line. New ones come over the live stream.
  const { data } = useQuery({
    ...channelsQuery,
    staleTime: 60_000,
    refetchInterval: 120_000,
    retry: false,
  });
  const unread = data?.channels.find((entry) => entry.unread && entry.latest);
  const from = unread?.latest?.sender;
  const name = from && (from.kind === "agent" ? from.handle : from.name);
  const waiting = unread && unread.channel !== channel ? unread.channel : null;
  const newest = unread?.latest?.id;
  useEffect(() => {
    if (!waiting || !name) return;
    const id = toast(t("desks.wrote", { name }), {
      // A line put away stays away; the next message gets its own.
      id: `message-${newest}`,
      duration: Number.POSITIVE_INFINITY,
      action: {
        label: t("desks.read"),
        onClick: () => setChannel(waiting),
      },
    });
    return () => {
      toast.dismiss(id);
    };
  }, [waiting, newest, name, t]);
  return channel && <Drawer channel={channel} close={() => setChannel(null)} />;
}
