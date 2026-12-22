import { useCallback, useEffect, useState } from "react";
import { part } from "../lib/part";
import { onOpenChat } from "./relay";

const Drawer = part(() => import("./RelayDrawer").then((m) => m.Drawer));

function useHashChannel(open: (channel: string) => void) {
  useEffect(() => {
    const read = () => {
      const match = /^#chat=(.+)$/.exec(window.location.hash);
      if (!match) return;
      open(decodeURIComponent(match[1]));
      history.replaceState(
        null,
        "",
        window.location.pathname + window.location.search,
      );
    };
    read();
    window.addEventListener("hashchange", read);
    return () => window.removeEventListener("hashchange", read);
  }, [open]);
}

export function ChatDrawer() {
  const [open, setOpen] = useState(false);
  const [channel, setChannel] = useState("room:team");
  const show = useCallback((next?: string) => {
    if (next) setChannel(next);
    setOpen(true);
  }, []);
  useHashChannel(show);
  useEffect(() => onOpenChat(() => show()), [show]);

  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (
        (event.metaKey || event.ctrlKey) &&
        !event.altKey &&
        !event.shiftKey &&
        event.key.toLowerCase() === "j"
      ) {
        event.preventDefault();
        setOpen((value) => !value);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <>
      {open && (
        <Drawer
          channel={channel}
          setChannel={setChannel}
          close={() => setOpen(false)}
        />
      )}
    </>
  );
}
