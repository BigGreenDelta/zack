import {
  englishNames,
  pageAddress,
  pageAddresses,
} from "@zack/core/page-addresses";
import { expect, it } from "vitest";
import { getRouter } from "./router";
import { Route as AppRoute } from "./routes/_app";

const origin = "https://zack.example.test";
it("keeps project keys through validation and opens numeric panel links", () => {
  const parse = AppRoute.options.validateSearch;
  if (typeof parse !== "function") throw new Error("Missing validator");
  expect(parse({ t: "hOmE-2" })).toMatchObject({ t: "HOME-2" });
  expect(parse({ t: "Z-299" })).toMatchObject({ t: 299 });
  expect(parse({ t: 299 })).toMatchObject({ t: 299 });
  expect(parse({ t: "HOME-0" })).toMatchObject({ t: undefined });
});

const inward = (path: string) => {
  const url = pageAddresses.input({ url: new URL(path, origin) });
  return url.href.slice(origin.length);
};
const pairs = [
  ["/alle/HOME-12", "/tasks/HOME-12"],
  ["/t/home-12", "/t/home-12"],
  ["/alle/Z-299", "/tasks/Z-299"],
  ["/t/z-299", "/t/z-299"],
  [
    "/alle?ansicht=board&wer=mia&ordnung=faellig",
    "/tasks?view=board&who=mia&sort=due",
  ],
  [
    "/alle?status=alle&urheber=mensch&tag=alle",
    "/tasks?status=all&origin=human&tag=alle",
  ],
  [
    `/alle?projekt=kiln&felder=${encodeURIComponent('{"alle":"zeit"}')}&feldsort=alle&absteigend=true`,
    `/tasks?project=kiln&fields=${encodeURIComponent('{"alle":"zeit"}')}&fieldsort=alle&descending=true`,
  ],
  ["/projekte", "/projects"],
  ["/projekte/kiln?tab=crm&kontakt=c-1", "/projects/kiln?tab=crm&contact=c-1"],
  ["/ideen/I-12#evidence-1", "/ideas/I-12#evidence-1"],
  [
    "/ideen?ansicht=vorlagen#playbook-kiln",
    "/ideas?view=templates#playbook-kiln",
  ],
  [
    "/verlauf?von=mia&ab=2026-01-02&bis=2026-01-09",
    "/history?by=mia&from=2026-01-02&to=2026-01-09",
  ],
  ["/zeit?tab=abrechnung", "/time?tab=billing"],
  ["/asse?tab=erfolge", "/aces?tab=wins"],
  ["/schluessel", "/keys"],
  ["/pinnwand", "/pinboard"],
  ["/backlog?tab=papierkorb", "/backlog?tab=trash"],
  ["/?heute=true&t=12", "/?today=true&t=12"],
] as const;

it.each(pairs)("shows %s as %s and leads back", (route, english) => {
  expect(pageAddress(route)).toBe(english);
  expect(inward(english)).toBe(route);
  // A link from before keeps working.
  expect(inward(route)).toBe(route);
});

it("leaves every other address alone", () => {
  for (const path of [
    "/wiki/alle",
    "/wiki/kiln-notes?t=3",
    "/wiki/fuer-agenten",
    "/wiki/for-agents",
    "/projekte-alt",
    "/login?next=%2Fverlauf%3Fvon%3Dmia",
    "/verbinden?client_id=a%20b&sig=x%2By&von=1",
    "/api/v1/files/1?von=2",
    "/inbox?r=0d9f",
  ])
    expect(inward(path)).toBe(path);
});

it("leads into the one-time pages without renaming them for the browser", () => {
  expect(pageAddress("/willkommen?token=t0ken")).toBe("/welcome?token=t0ken");
  expect(inward("/welcome?token=t0ken")).toBe("/willkommen?token=t0ken");
  expect(inward("/connect?user_code=ABCD")).toBe("/verbinden?user_code=ABCD");
  const url = new URL("/verbinden?user_code=ABCD", origin);
  expect(pageAddresses.output({ url }).href).toBe(url.href);
});

it("names only routes that exist, and shows links in English", () => {
  const router = getRouter();
  for (const [route] of pairs) {
    const { pathname } = new URL(route, origin);
    const ids = router.getMatchedRoutes(pathname)[0].map((r) => r.id);
    expect(ids.join(), route).not.toContain("/$,");
    expect(ids.at(-1), route).not.toBe("/_app/$");
  }
  const built = router.buildLocation({
    to: "/projekte/$slug",
    params: { slug: "kiln" },
  });
  expect(built.publicHref).toBe("/projects/kiln");
  expect(built.pathname).toBe("/projekte/kiln");
});

it("hides no route behind an English name", () => {
  const firsts = Object.keys(getRouter().routesByPath).map(
    (path) => path.split("/")[1],
  );
  expect(firsts).toContain("projekte");
  expect(englishNames.filter((name) => firsts.includes(name))).toEqual([]);
});
