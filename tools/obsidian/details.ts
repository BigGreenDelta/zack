import {
  type Fields,
  type Links,
  pageLink,
  shownAs,
  tagsOf,
} from "./markdown.ts";

const all = (value: string | string[] | undefined) =>
  (Array.isArray(value) ? value : [value ?? ""])
    .map((item) => item.trim())
    // The ways YAML writes that there is no value.
    .filter((item) => item && item !== "~" && item.toLowerCase() !== "null");

const upper = (text: string) => text[0].toUpperCase() + text.slice(1);
const sourceKeys = /^(?:url|source|homepage|repo)$|^url_/;
/** `date_published`, `meeting_date` and the names without the word. */
const dateNames = [
  "created",
  "date",
  "published",
  "updated",
  "modified",
  "revised",
  "fetched",
  "ingested",
  "due",
];
function dateLabel(key: string) {
  const name = key.replace(/^date_/, "");
  if (dateNames.includes(name)) return upper(name);
  return /^date_|_date$/.test(key) ? upper(key.replaceAll("_", " ")) : "";
}

/** Plain text as Markdown that shows the same signs; web addresses stay. */
function plain(text: string) {
  return (
    text
      .split(/(https?:\/\/[^\s<>]+)/)
      .map((part, index) =>
        index % 2
          ? part
          : part
              .replace(/\\(?=[!-/:-@[-`{-~])/g, "\\\\")
              .replace(/[`[\]]|<(?=[a-z/!?])|&(?=#?\w+;)|~(?!\d)/gi, "\\$&")
              // Between spaces or letters these are no marks.
              .replace(/(?<!\s)\*|\*(?!\s)/g, "\\*")
              .replace(/(?<![\p{L}\p{N}])_|_(?![\p{L}\p{N}])/gu, "\\_"),
      )
      .join("")
      // What would start a list, a heading, a quote, a line or code.
      .replace(/^(?=[-+](?:\s|$)|#{1,6}(?:\s|$)|[>|]|[-=]{2}|~{3})/, "\\")
      .replace(/^(\d+)([.)])(?=\s|$)/, "$1\\$2")
  );
}

/**
 * What a note's properties say, as the last section of its page: for pages
 * that are no copies any more, where the box at the top is gone.
 */
export function details(fields: Fields, links: Pick<Links, "resolve">) {
  const unresolved: string[] = [];
  let places = 0;
  /** Undefined for a link to a page that was left out. */
  const inline = (text: string) => {
    let leftOut = false;
    const shown = text
      .split(/(\[\[[^[\]\n]+\]\])/)
      .map((part, index) => {
        if (index % 2 === 0) return plain(part);
        const [target, ...labels] = part.slice(2, -2).split(/\\?\|/);
        const cut = target.indexOf("#");
        const name = (cut < 0 ? target : target.slice(0, cut)).trim();
        const place = cut < 0 ? "" : target.slice(cut + 1).trim();
        const label = labels.join("|").trim() || shownAs(name, place);
        const found = name ? links.resolve(name) : undefined;
        if (!found) {
          if (name) unresolved.push(name);
          return plain(label);
        }
        if (found.kind === "file")
          return `[${plain(label)}](/api/v1/files/${found.id})`;
        if (found.leftOut) leftOut = true;
        if (place) places++;
        return pageLink(found.slug, place, label);
      })
      .join("");
    return leftOut && /^\[\[[^[\]]+\]\]$/.test(text) ? undefined : shown;
  };
  const seen = new Set<string>();
  const show = (items: string[]) =>
    items.flatMap((item) => {
      const text = /^https?:\/\/[^\s<>]+$/.test(item)
        ? `<${item}>`
        : inline(item);
      if (!text || seen.has(text)) return [];
      seen.add(text);
      return [text];
    });

  const lines: string[] = [];
  const line = (label: string, items: string[]) => {
    const text = items.map((item) => inline(item) ?? "").filter(Boolean);
    const whole = `- ${label}: ${text.join(", ")}`;
    if (text.length && !lines.includes(whole)) lines.push(whole);
  };
  const keys = Object.keys(fields);
  const sources = keys.filter((key) => sourceKeys.test(key));
  const said = sources.flatMap((key) => all(fields[key]));
  // `url: https://...` beside `source: youtube`: the word says what kind.
  const isLink = (item: string) => /^https?:\/\/|\[\[/.test(item);
  const found = show(said.filter(isLink));
  const words = show(said.filter((item) => !isLink(item)));
  if (found.length || words.length)
    lines.push(
      `- Source: ${found.length ? `${found.join(", ")}${words.length ? ` (${words.join(", ")})` : ""}` : words.join(", ")}`,
    );
  line("Author", [...all(fields.author), ...all(fields.authors)]);
  const dates = keys.filter(dateLabel);
  const rank = (key: string) => {
    const at = dateNames.indexOf(key.replace(/^date_/, ""));
    return at < 0 ? dateNames.length : at;
  };
  for (const key of dates.sort((a, b) => rank(a) - rank(b)))
    line(dateLabel(key), all(fields[key]));
  for (const key of ["type", "status", "confidence"])
    line(upper(key), all(fields[key]));
  line(
    "Tags",
    all(tagsOf(fields)).map((tag) => `#${tag}`),
  );

  const section = (title: string, items: string[]) =>
    items.length
      ? [`### ${title}\n\n${items.map((item) => `- ${item}`).join("\n")}`]
      : [];
  const parts = [
    ...(lines.length ? [lines.join("\n")] : []),
    ...section("Key claims", show(all(fields.key_claims))),
    ...section("Sources", show(all(fields.sources))),
    ...section("Related pages", show(all(fields.related))),
  ];
  return {
    text: parts.length ? ["## Details", ...parts].join("\n\n") : "",
    unresolved,
    places,
  };
}
