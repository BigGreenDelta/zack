import { useLocation } from "@tanstack/react-router";
import type { StartView } from "@zack/core/view";
import { useCallback } from "react";
import { useView } from "../settings/view";
import type { NavItem } from "./nav";

type StartSearch = { heute?: boolean; alle?: boolean; wer?: string };

/**
 * `/` opens with what the person chose: my day or everybody's tasks. Each has
 * an address of its own too (`?heute`, `?alle`), and one person's tasks
 * (`?wer`) are part of everybody's.
 */
export const showsDay = (search: StartSearch, start: StartView) =>
  search.heute === true || (start === "day" && !search.alle && !search.wer);

/** Whether my day is on screen. */
export function useDayShown() {
  const { start } = useView();
  return useLocation({
    select: ({ pathname, search }) =>
      pathname === "/" && showsDay(search as StartSearch, start),
  });
}

/** Everybody's open tasks, whatever `/` opens with. */
export const allTasks = (start: StartView) =>
  ({
    to: "/",
    search: start === "day" ? { alle: true as const } : {},
  }) as const;

export function useAllTasks() {
  return allTasks(useView().start);
}

/** Where a place of the navigation leads. */
export function useNavTarget() {
  const { design, start } = useView();
  return useCallback(
    ({ to, search }: Pick<NavItem, "to" | "search">) => {
      if (to !== "/") return { to, search: {} } as const;
      if (search)
        return {
          to,
          // My day is the start itself, where it was chosen for that.
          search: start === "day" ? {} : { heute: true as const },
        } as const;
      // Classic's "Aufgaben" is the page with every view of them.
      return design === "classic"
        ? ({ to: "/alle", search: {} } as const)
        : allTasks(start);
    },
    [design, start],
  );
}
