import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
} from "@tanstack/react-router";
import { expect, it } from "vitest";
import { type SettingsSection, settingsSearch } from "./section-ids";
import {
  answerSettings,
  closeSettings,
  forgetSection,
  openSettingsAt,
  settingsList,
  showSettings,
} from "./settings-place";

async function app(...entries: string[]) {
  const root = createRootRoute({
    validateSearch: (search: Record<string, unknown>) => ({
      settings: settingsSearch(search.settings),
    }),
  });
  const page = (path: string) =>
    createRoute({ getParentRoute: () => root, path });
  const router = createRouter({
    routeTree: root.addChildren([page("/"), page("/projects")]),
    history: createMemoryHistory({ initialEntries: entries }),
  });
  // Without a browser the router takes itself for a server and stays where it
  // is; the step it would take is built and written to the history here.
  router.navigate = async (options) => {
    const { publicHref, state } = router.buildLocation(options as never);
    router.history[options.replace ? "replace" : "push"](publicHref, state);
  };
  router.history.subscribe(router.updateLatestLocation);
  const settle = async () => {
    await new Promise((resolve) => setTimeout(resolve, 5));
    router.updateLatestLocation();
  };
  await settle();
  return {
    router,
    settle,
    show: async (place: true | SettingsSection, mark?: string) => {
      showSettings(router, place, mark);
      await settle();
    },
    at: () => {
      const { pathname, search } = router.latestLocation;
      return [pathname, (search as { settings?: unknown }).settings];
    },
    state: () => router.history.location.state,
  };
}

it("knows its sections in an address and ignores anything else", () => {
  expect(settingsSearch(true)).toBe(true);
  expect(settingsSearch("groups")).toBe("groups");
  // A name that is no section opens the window all the same.
  for (const other of ["nope", "true"])
    expect(settingsSearch(other)).toBe(true);
  for (const other of [undefined, false, "", 1, ["groups"]])
    expect(settingsSearch(other)).toBeUndefined();
});

it("opens the section of a link, also after a reload", async () => {
  expect((await app("/?settings=device")).at()).toEqual(["/", "device"]);
  expect((await app("/projects?settings=true")).at()).toEqual([
    "/projects",
    true,
  ]);
});

it("goes back section by section, and closes from any depth", async () => {
  const { router, show, at, settle } = await app("/", "/projects");
  await show(true);
  await show("language");
  await show("groups");
  expect(at()).toEqual(["/projects", "groups"]);
  router.history.back();
  await settle();
  expect(at()).toEqual(["/projects", "language"]);
  router.history.forward();
  await settle();
  closeSettings(router);
  await settle();
  expect(at()).toEqual(["/projects", undefined]);
  // The way back does not lead into the settings again.
  router.history.back();
  await settle();
  expect(at()).toEqual(["/", undefined]);
});

it("closes a window that a link opened without leaving the page", async () => {
  const { router, show, at, settle } = await app(
    "/",
    "/projects?settings=device",
  );
  closeSettings(router);
  await settle();
  expect(at()).toEqual(["/projects", undefined]);
  const other = await app("/projects?settings=device");
  await other.show("language");
  closeSettings(other.router);
  await other.settle();
  expect(other.at()).toEqual(["/projects", undefined]);
  await show("device");
  expect(at()).toEqual(["/projects", "device"]);
});

it("leads from a section to the list on a phone", async () => {
  const { router, show, at, settle } = await app("/");
  await show(true);
  await show("device");
  settingsList(router);
  await settle();
  expect(at()).toEqual(["/", true]);
  const linked = await app("/?settings=device");
  settingsList(linked.router);
  await linked.settle();
  expect(linked.at()).toEqual(["/", true]);
});

it("points a setting out once, without a step in the history", async () => {
  const { router, show, state, at, settle } = await app("/", "/projects");
  await show("device");
  await show("device", "sounds");
  expect(state().settingsMark).toBe("sounds");
  await show("language");
  expect(state().settingsMark).toBeUndefined();
  closeSettings(router);
  await settle();
  expect(at()).toEqual(["/projects", undefined]);
});

it("opens a section from anywhere while the window listens", () => {
  const calls: unknown[] = [];
  const quiet = answerSettings((...call) => calls.push(call));
  openSettingsAt("areas", "area-time");
  quiet();
  openSettingsAt("areas");
  expect(calls).toEqual([["areas", "area-time"]]);
});

it("forgets a section in place, without a step in the history", async () => {
  const { router, settle, at } = await app("/projects?settings=groups");
  const { length } = router.history;
  forgetSection(router);
  await settle();
  expect(at()).toEqual(["/projects", true]);
  expect(router.history.length).toBe(length);
});
