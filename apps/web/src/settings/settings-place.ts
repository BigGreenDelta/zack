import type { AnyRouter, HistoryState } from "@tanstack/react-router";
import { type SettingsSection, settingsSearch } from "./section-ids";

declare module "@tanstack/react-router" {
  interface HistoryState {
    settingsPushed?: true;
    /** How many steps back lead out of the settings. */
    settingsDepth?: number;
    /** The step before this one is the list of sections. */
    settingsFromList?: true;
    /** The setting to point out, chosen in a search. */
    settingsMark?: string;
  }
}

type Place = true | SettingsSection;

const placeOf = (router: AnyRouter) =>
  settingsSearch(
    (router.latestLocation.search as { settings?: unknown }).settings,
  );

function go(
  router: AnyRouter,
  settings: Place | undefined,
  state: Partial<HistoryState>,
  replace: boolean,
) {
  void router.navigate({
    to: ".",
    search: (previous: object) => ({ ...previous, settings }),
    hash: true,
    state: (previous: HistoryState) => ({
      ...previous,
      settingsFromList: undefined,
      settingsMark: undefined,
      ...state,
    }),
    replace,
    resetScroll: false,
  });
}

/** Opens the settings, or another section of them: one step in the history. */
export function showSettings(router: AnyRouter, place: Place, mark?: string) {
  const now = placeOf(router);
  if (now === place && !mark) return;
  const { state } = router.history.location;
  if (now === place)
    return go(
      router,
      place,
      { settingsFromList: state.settingsFromList, settingsMark: mark },
      true,
    );
  go(
    router,
    place,
    {
      // Opened by a link there is nothing of ours to go back to.
      settingsPushed: now ? state.settingsPushed : true,
      settingsDepth: now ? (state.settingsDepth ?? 1) + 1 : 1,
      settingsFromList: now === true ? true : undefined,
      settingsMark: mark,
    },
    false,
  );
}

/** Leaves the settings for the page they were opened on. */
export function closeSettings(router: AnyRouter) {
  const { settingsPushed, settingsDepth } = router.history.location.state;
  if (settingsPushed) return router.history.go(-(settingsDepth ?? 1));
  go(
    router,
    undefined,
    { settingsPushed: undefined, settingsDepth: undefined },
    true,
  );
}

/** On a phone: from a section to the list. */
export function settingsList(router: AnyRouter) {
  if (router.history.location.state.settingsFromList)
    return router.history.back();
  go(router, true, {}, true);
}

/** The section of the address is not for this person: the window without one. */
export const forgetSection = (router: AnyRouter) => go(router, true, {}, true);

let request: ((section: SettingsSection, mark?: string) => void) | undefined;

/** Opens one section, from anywhere; `mark` points a setting out. */
export const openSettingsAt = (section: SettingsSection, mark?: string) =>
  request?.(section, mark);

export function answerSettings(next: typeof request) {
  request = next;
  return () => {
    if (request === next) request = undefined;
  };
}
