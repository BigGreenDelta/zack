/**
 * English addresses for the web app's pages. The routes keep their own names;
 * this table is the one place that says what people see and share instead.
 * The router reads it in both directions (apps/web/src/router.tsx), links in
 * mails, pushes and answers to agents only outwards. An address that is not
 * listed stays as it is, and every route also answers under its own name.
 */
const pages: Record<string, string> = {
  alle: "tasks",
  asse: "aces",
  ideen: "ideas",
  pinnwand: "pinboard",
  projekte: "projects",
  schluessel: "keys",
  verlauf: "history",
  zeit: "time",
};

/** The team's page for agents: its slug is fixed, its address is not. */
export const agentPageAddress = "for-agents";
const wikiPages: Record<string, string> = { "fuer-agenten": agentPageAddress };

/**
 * Pages that show or take a one-time token: English leads there, and the
 * browser goes on to the route's own name, which the sign-in code knows.
 */
const entrances: Record<string, string> = {
  verbinden: "connect",
  willkommen: "welcome",
};

/** The words after the `?`, on every page but the entrances. */
const params: Record<string, string> = {
  ab: "from",
  alle: "all",
  ansicht: "view",
  ass: "ace",
  bis: "to",
  blockiert: "blocked",
  ebene: "tier",
  erfolg: "win",
  gewicht: "weight",
  heute: "today",
  kontakt: "contact",
  neu: "new",
  ordnung: "sort",
  projekt: "project",
  routinen: "routines",
  spaeter: "later",
  suche: "search",
  urheber: "origin",
  von: "by",
  vorwoche: "lastweek",
  wer: "who",
  zeit: "period",
};

/** Named choices of a parameter; names people gave (`wer`, `tag`) stay. */
const values: Record<string, Record<string, string>> = {
  ansicht: {
    archiv: "archive",
    experimente: "experiments",
    vorlagen: "templates",
    wand: "wall",
  },
  ordnung: { faellig: "due", geaendert: "changed" },
  status: { alle: "all" },
  tab: {
    abrechnung: "billing",
    alle: "all",
    auswertung: "reports",
    erfolge: "wins",
    hebel: "levers",
    kalender: "calendar",
    kontakte: "contacts",
    meine: "mine",
    papierkorb: "trash",
    produkte: "products",
    routinen: "routines",
    tag: "day",
    ueberblick: "overview",
    woche: "week",
  },
  urheber: { mensch: "human" },
};

const flip = (table: Record<string, string>) =>
  Object.fromEntries(Object.entries(table).map(([from, to]) => [to, from]));
const pick = <Key extends string | undefined>(
  table: Record<string, string>,
  key: Key,
) => (key !== undefined && Object.hasOwn(table, key) ? table[key] : key);

const fromEnglish = {
  pages: flip(pages),
  wikiPages: flip(wikiPages),
  entrances: flip(entrances),
  params: flip(params),
};

/** Pages whose route is English already; their parameters are in the table. */
const english = ["", "agents", "backlog", "inbox", "meetings", "team", "wiki"];

/** The same address with English names, or with the routes' own (`inward`). */
function rewrite(from: URL, inward: boolean) {
  const url = new URL(from);
  const table = inward ? fromEnglish : { pages, wikiPages, params };
  const [, first, second, ...rest] = url.pathname.split("/");
  if (inward && Object.hasOwn(fromEnglish.entrances, first))
    url.pathname = `/${fromEnglish.entrances[first]}`;
  const page = pick(table.pages, first);
  const route = inward ? page : first;
  if (!english.includes(first) && !Object.hasOwn(pages, route)) return url;
  const slug = first === "wiki" ? pick(table.wikiPages, second) : second;
  if (page !== first || slug !== second)
    url.pathname = `/${[page, slug, ...rest].filter((part) => part !== undefined).join("/")}`;
  const query = [...url.searchParams].map(([key, value]) => {
    const name = pick(table.params, key);
    const choices = values[inward ? name : key] ?? {};
    return [name, pick(inward ? flip(choices) : choices, value)];
  });
  if (`${query}` !== `${[...url.searchParams]}`)
    url.search = new URLSearchParams(query).toString();
  return url;
}

/** The router's `rewrite` option. */
export const pageAddresses = {
  input: ({ url }: { url: URL }) => rewrite(url, true),
  output: ({ url }: { url: URL }) => rewrite(url, false),
};

/** `/projekte/kiln?tab=crm` as people read it: `/projects/kiln?tab=crm`. */
export function pageAddress(path: string) {
  const url = rewrite(new URL(path, "http://page.invalid"), false);
  const [, first, ...rest] = url.pathname.split("/");
  if (Object.hasOwn(entrances, first))
    url.pathname = `/${[entrances[first], ...rest].join("/")}`;
  return `${url.pathname}${url.search}${url.hash}`;
}
