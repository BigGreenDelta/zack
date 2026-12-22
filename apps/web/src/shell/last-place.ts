import { useLocation } from "@tanstack/react-router";
import { useEffect } from "react";

let place = "/";

/** The page the team room was opened from; the start when it was a link. */
export const lastPlace = () => place;

/** Mount once, in the app's frame. */
export function useLastPlace() {
  const href = useLocation({
    select: ({ pathname, href }) => (pathname === "/team" ? null : href),
  });
  useEffect(() => {
    if (href) place = href;
  }, [href]);
}
