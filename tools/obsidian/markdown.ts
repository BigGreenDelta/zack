/**
 * Obsidian Markdown to Zack Markdown and back. Every change made on the way
 * in is either undone by a general rule or noted in the page's `Kept`, so
 * that `restorePage(convertNote(note))` gives the same bytes. The importer
 * checks that for every note and keeps the whole text when it ever fails.
 */

export type Target =
  /** `leftOut`: its page is archived, because `skip` names the note. */
  | { kind: "note"; slug: string; leftOut?: boolean }
  | { kind: "file"; id: string; image: boolean };

/** What a link in one note points at, and how a page is named in a link. */
export type Links = {
  resolve(target: string): Target | undefined;
  /** The shortest link text for a page of this vault. */
  noteName(slug: string): string | undefined;
  fileName(id: string): { name: string; image: boolean } | undefined;
};

/** What the page itself cannot show, kept in the import state. */
export type Kept = {
  /** Frontmatter and a heading that repeats the title. */
  head?: string;
  /** Zack link -> the Obsidian text, where the general rule gives another. */
  links?: Record<string, string | string[]>;
  /** Callout heads in order: [in Zack, in Obsidian]. */
  callouts?: [string, string][];
  /** The section made of the properties, with the empty lines before it. */
  details?: string;
  /** The whole note, when the steps above cannot be undone exactly. */
  full?: string;
};

export type Fields = Record<string, string | string[]>;

export const marker = "Copy of an Obsidian ";
export const frontmatter =
  /^\uFEFF?---[ \t]*\r?\n((?:[^\n]*\n)*?)---[ \t]*(?:\r?\n|$)/;

const unquote = (value: string) => {
  const text = value.trim();
  const quoted = /^"(.*)"$|^'(.*)'$/s.exec(text);
  if (!quoted) return text.replace(/\s+#.*$/, "");
  return quoted[1] === undefined
    ? quoted[2].replace(/''/g, "'")
    : quoted[1].replace(/\\(["\\])/g, "$1");
};

/** Splits `a, "b, c", [[d, e]]` at the commas between items. */
function inlineList(text: string) {
  const items =
    text.match(/"(?:\\.|[^"\\])*"|'[^']*'|\[\[.*?\]\]|[^,]+/g) ?? [];
  return items.map(unquote).filter(Boolean);
}

/**
 * The flat properties Obsidian writes: text, numbers, dates and lists.
 * Deeper YAML is not read, only kept, because the text itself is kept.
 */
export function readFields(note: string): Fields {
  const fields: Fields = Object.create(null);
  const block = frontmatter.exec(note)?.[1];
  if (!block) return fields;
  let key: string | undefined;
  for (const line of block.split(/\r?\n/)) {
    const top = /^([^\s#:-][^:]*):(?:[ \t]+(.*))?$/.exec(line);
    if (top) {
      key = top[1].trim().toLowerCase();
      const value = (top[2] ?? "").trim();
      fields[key] =
        value.startsWith("[") && !value.startsWith("[[") && value.endsWith("]")
          ? inlineList(value.slice(1, -1))
          : /^[|>][+-]?$/.test(value)
            ? ""
            : unquote(value);
      continue;
    }
    if (!key) continue;
    const item = /^\s*-(?:\s+(.*))?$/.exec(line);
    const before = fields[key];
    if (item)
      fields[key] = [
        ...(Array.isArray(before) ? before : before ? [before] : []),
        unquote(item[1] ?? ""),
      ].filter(Boolean);
    else if (line.trim() && !Array.isArray(before))
      fields[key] = `${before} ${line.trim()}`.trim();
  }
  return fields;
}

const list = (value: string | string[] | undefined, split: RegExp) =>
  (Array.isArray(value) ? value : (value ?? "").split(split))
    .map((item) => item.trim())
    .filter(Boolean);

export const tagsOf = (fields: Fields) => [
  ...new Set(
    list(fields.tags ?? fields.tag, /[,\s]+/).map((tag) =>
      tag.replace(/^#/, ""),
    ),
  ),
];
export const aliasesOf = (fields: Fields) =>
  list(fields.aliases ?? fields.alias, /,/);

/** Changes one property of a note's head and leaves the others as written. */
export function setField(head: string, key: string, value: string | string[]) {
  const quote = (text: string) =>
    /^[\p{L}\p{N}][\p{L}\p{N} ._/-]*$/u.test(text) && !/^[\d.]+$/.test(text)
      ? text
      : JSON.stringify(text);
  const line = Array.isArray(value)
    ? `${key}:\n${value.map((item) => `  - ${quote(item)}\n`).join("")}`
    : `${key}: ${quote(value)}\n`;
  const match = frontmatter.exec(head);
  if (!match) return `---\n${line}---\n${head}`;
  const lines = (match[1] ?? "").split(/(?<=\n)/);
  const start = lines.findIndex((text) =>
    text.toLowerCase().startsWith(`${key}:`),
  );
  if (start < 0) lines.push(line);
  else {
    let end = start + 1;
    while (end < lines.length && /^(?:\s|-\s)/.test(lines[end])) end++;
    lines.splice(start, end - start, line);
  }
  const open = head.indexOf("\n") + 1;
  return (
    head.slice(0, open) + lines.join("") + head.slice(open + match[1].length)
  );
}

/** Where code is: links and callouts in it are text. */
function codeRanges(text: string) {
  const ranges: [number, number][] = [];
  let fence: { mark: string; start: number } | undefined;
  let at = 0;
  let plain = 0;
  const inline = (from: number, to: number) => {
    const runs = /`+|\n[ \t]*\r?\n/g;
    runs.lastIndex = from;
    let open: { size: number; start: number } | undefined;
    const waiting: { size: number; start: number; end: number }[] = [];
    for (
      let run = runs.exec(text);
      run && run.index < to;
      run = runs.exec(text)
    ) {
      if (run[0][0] === "\n") {
        // A code span ends with its paragraph; an unclosed run is text.
        if (open) {
          runs.lastIndex = open.start + open.size;
          waiting.push({ ...open, end: run.index });
          open = undefined;
        }
      } else if (open) {
        if (run[0].length === open.size) {
          ranges.push([open.start, runs.lastIndex]);
          open = undefined;
        }
      } else if (
        text[run.index - 1] !== "\\" &&
        !waiting.some(
          ({ size, end }) => size === run[0].length && run.index < end,
        )
      )
        open = { size: run[0].length, start: run.index };
    }
  };
  for (const line of text.split(/(?<=\n)/)) {
    const mark =
      /^(?:[ \t]*(?:>|[-*+]|\d+[.)])[ \t]?)*[ \t]*(`{3,}|~{3,})(.*)/.exec(line);
    if (fence) {
      if (
        mark &&
        mark[1][0] === fence.mark[0] &&
        mark[1].length >= fence.mark.length &&
        !mark[2].trim()
      ) {
        ranges.push([fence.start, at + line.length]);
        fence = undefined;
        plain = at + line.length;
      }
    } else if (mark && !(mark[1][0] === "`" && mark[2].includes("`"))) {
      inline(plain, at);
      fence = { mark: mark[1], start: at };
    }
    at += line.length;
  }
  if (fence) ranges.push([fence.start, text.length]);
  else inline(plain, text.length);
  return ranges.sort((a, b) => a[0] - b[0]);
}

/** Replaces matches that do not start or end in code. */
function replaceOutsideCode(
  text: string,
  pattern: RegExp,
  change: (match: RegExpExecArray) => string,
) {
  const code = codeRanges(text);
  let out = "";
  let from = 0;
  let next = 0;
  for (const match of text.matchAll(pattern)) {
    const start = match.index;
    const end = start + match[0].length;
    while (next < code.length && code[next][1] <= start) next++;
    const inCode = code
      .slice(next, next + 8)
      .some(([a, b]) => (a <= start && start < b) || (a < end && end < b));
    if (inCode) continue;
    out += text.slice(from, start) + change(match);
    from = end;
  }
  return out + text.slice(from);
}

const wiki = String.raw`(?<wikiBang>!?)\[\[(?<wiki>[^[\]\n]+?)\]\]`;
const escaped = String.raw`(?<escBang>!?)\\\[\\\[(?<esc>[^\n]*?)\\\]\\\]`;
const inlineLink = String.raw`(?<bang>!?)\[(?<label>(?:\\.|[^[\]\\\n])*)\]\((?<href><[^<>\n]+>|(?:[^\s()<>]|\([^\s()]*\))+)(?<title>\s+"[^"\n]*")?\)`;
const incoming = new RegExp(`${escaped}|${wiki}|${inlineLink}`, "g");
const outgoing = new RegExp(`${escaped}|${inlineLink}`, "g");
const zackHref = /^\/(?:wiki|api\/v1\/files)\/([\w-]+)(?:#(.*))?$/;

const encode = (text: string) =>
  encodeURIComponent(text).replace(
    /[!'()*]/g,
    (char) => `%${char.charCodeAt(0).toString(16).toUpperCase()}`,
  );
const decode = (text: string) => {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
};
const escapeLabel = (text: string) => text.replace(/[[\]]/g, "\\$&");
const inTable = (text: string, at: number) =>
  /^[ \t>]*\|/.test(text.slice(text.lastIndexOf("\n", at - 1) + 1, at));

export const baseName = (path: string) =>
  path.slice(path.lastIndexOf("/") + 1).replace(/\.md$/i, "");

/** The text Obsidian shows for a link without its own label. */
export const shownAs = (target: string, part: string) =>
  [baseName(target), ...part.split("#")].filter(Boolean).join(" > ");

export function pageLink(slug: string, part: string, label: string) {
  return `[${escapeLabel(label)}](/wiki/${slug}${part ? `#${encode(part)}` : ""})`;
}
function fileLink(
  target: { id: string; image: boolean },
  label: string,
  name: string,
  width: string | undefined,
) {
  const url = `/api/v1/files/${target.id}`;
  return target.image
    ? `![${escapeLabel(label)}](${url}${width ? ` "=${width}"` : ""})`
    : `[${escapeLabel(label || name)}](${url})`;
}

/** The Obsidian text for a link written in Zack; undefined leaves it alone. */
function toObsidian(
  match: RegExpExecArray,
  links: Pick<Links, "noteName" | "fileName">,
  table: boolean,
) {
  const {
    esc,
    escBang,
    bang,
    label = "",
    href = "",
    title,
  } = match.groups ?? {};
  if (esc !== undefined) return `${escBang}[[${esc}]]`;
  const zack = zackHref.exec(href);
  if (!zack) return undefined;
  const bar = table ? "\\|" : "|";
  const text = label.replace(/\\([[\]])/g, "$1");
  if (href.startsWith("/wiki/")) {
    const name = links.noteName(zack[1]);
    if (name === undefined) return undefined;
    const part = decode(zack[2] ?? "");
    const target = `${name}${part ? `#${part}` : ""}`;
    return `[[${target}${text === shownAs(name, part) ? "" : bar + text}]]`;
  }
  const file = links.fileName(zack[1]);
  if (!file) return undefined;
  const width = /"=(\d+)"/.exec(title ?? "")?.[1];
  const own = text && text !== baseName(file.name) && text !== file.name;
  return `${bang}[[${[file.name, ...(own ? [text] : []), ...(width ? [width] : [])].join(bar)}]]`;
}

const kinds = new Map(
  Object.entries({
    tip: "TIP",
    hint: "TIP",
    success: "TIP",
    check: "TIP",
    done: "TIP",
    important: "IMPORTANT",
    warning: "WARNING",
    attention: "WARNING",
    caution: "CAUTION",
    danger: "CAUTION",
    error: "CAUTION",
    bug: "CAUTION",
    failure: "CAUTION",
    fail: "CAUTION",
    missing: "CAUTION",
  }),
);
const native = /^(?:note|tip|important|warning|caution)$/i;
const calloutHead =
  /^((?:[ \t]*>[ \t]?)+)\[!([^\]\r\n]+)\]([+-]?)([^\r\n]*)(?=(\r?\n[ \t>]*[^\s>])?)/gm;

const quoteDepth = (line: string) =>
  /^[ \t>]*/.exec(line)?.[0].replace(/[^>]/g, "").length ?? 0;

/** Zack has five callouts without a title: the title becomes a bold line. */
function convertCallouts(text: string, kept: [string, string][]) {
  return replaceOutsideCode(text, calloutHead, (match) => {
    const [whole, quote, type, fold, rest, more] = match;
    // In the middle of a quote it is text, in Obsidian and in Zack.
    const before = text.lastIndexOf("\n", match.index - 2) + 1;
    if (
      match.index &&
      quoteDepth(text.slice(before, match.index)) >= quoteDepth(quote)
    )
      return whole;
    if (native.test(type) && !fold && !rest.trim()) return whole;
    const name = type.split("|")[0].trim();
    const title =
      rest.trim() ||
      (native.test(name) ? "" : name[0].toUpperCase() + name.slice(1));
    const next = more
      ? /^\r?\n([ \t>]*)/.exec(more)?.[1].replace(/[^>]/g, "").length
      : 0;
    const depth = quote.replace(/[^>]/g, "").length;
    const lines = [`${quote}[!${kinds.get(name.toLowerCase()) ?? "NOTE"}]`];
    if (title)
      lines.push(quote + (title.includes("**") ? title : `**${title}**`));
    if (title && next === depth) lines.push(quote.trimEnd());
    const out = lines.join("\n");
    kept.push([out, whole]);
    return out;
  });
}

/** Splits off what Zack shows elsewhere: frontmatter and a repeated title. */
function splitHead(note: string, title: string) {
  const front = frontmatter.exec(note)?.[0] ?? "";
  const heading = /^(?:[ \t]*\r?\n)*#[ \t]+([^\r\n]*?)[ \t]*(?:\r?\n|$)/.exec(
    note.slice(front.length),
  );
  let end =
    front.length + (heading && heading[1] === title ? heading[0].length : 0);
  if (end) end += /^(?:[ \t]*\r?\n)*/.exec(note.slice(end))?.[0].length ?? 0;
  return { head: note.slice(0, end), body: note.slice(end) };
}

const shownFields = [
  "type",
  "status",
  "created",
  "date",
  "updated",
  "modified",
  "published",
  "due",
];
/** The box above an imported note: where its master is, and its properties. */
export function banner(path: string, fields: Fields) {
  const plain = (value: string | string[]) =>
    (Array.isArray(value) ? value.join(", ") : value)
      .replace(/\[\[(?:[^\]|]*\|)?([^\]]*)\]\]/g, "$1")
      .replace(/[\\`*_[\]<>~]/g, "\\$&")
      .slice(0, 200);
  const shown = shownFields.flatMap((key) =>
    fields[key]?.length
      ? [`${key[0].toUpperCase()}${key.slice(1)}: ${plain(fields[key])}`]
      : [],
  );
  const tags = tagsOf(fields);
  if (tags.length) shown.push(`Tags: ${plain(tags.map((tag) => `#${tag}`))}`);
  return [
    "> [!NOTE]",
    `> ${marker}note, \`${path.replaceAll("`", "'")}\`. Change it in Obsidian: a refresh replaces this page.`,
    ...(shown.length ? [">", `> ${shown.join(" - ")}`] : []),
  ].join("\n");
}
export function stripBanner(page: string) {
  if (!page.startsWith(`> [!NOTE]\n> ${marker}`)) return page;
  return page.replace(/^(?:>[^\n]*(?:\n|$))+\n?/, "");
}

/** Puts the section with the properties at the end of a page's text. */
export function addDetails(text: string, details: string) {
  if (!details) return text;
  if (!text) return details;
  // Code that nobody closed would go on to the end of the page. In a list or
  // quote it ends there, and one more fence would open code.
  const probe = `${text}\n\n#`;
  const open = codeRanges(probe).find(
    ([start, end]) => start < text.length && end === probe.length,
  );
  const mark = open && /^(`{3,}|~{3,})/.exec(text.slice(open[0]))?.[1];
  const line = text.endsWith("\n") ? "" : "\n";
  return `${text}${line}${mark ? `${mark}\n` : ""}\n${details}`;
}
export function stripDetails(page: string, kept: Kept) {
  if (!kept.details) return page;
  // Someone may have changed the empty lines around it.
  for (const text of [kept.details, kept.details.trim()]) {
    const at = page.lastIndexOf(text);
    if (at >= 0) return page.slice(0, at) + page.slice(at + text.length);
  }
  return page;
}

export type Converted = {
  page: string;
  kept: Kept;
  /** Link targets that name nothing in the vault. */
  unresolved: string[];
  callouts: number;
  /** Links to a heading or block: they open the page, not the place. */
  places: number;
};

export function convertNote(
  note: string,
  title: string,
  path: string,
  self: string,
  links: Links,
  /** The last section of a page that is no copy: it has no box at the top. */
  details?: string,
): Converted {
  const { head, body } = splitHead(note, title);
  const unresolved: string[] = [];
  const written = new Map<string, string[]>();
  const special = new Set<string>();
  let places = 0;
  const linked = replaceOutsideCode(body, incoming, (match) => {
    const [whole] = match;
    const table = inTable(body, match.index);
    const g = match.groups ?? {};
    const convert = () => {
      if (g.wiki !== undefined) {
        const [target, ...labels] = g.wiki.split(/\\?\|/);
        const cut = target.indexOf("#");
        const name = (cut < 0 ? target : target.slice(0, cut)).trim();
        const part = cut < 0 ? "" : target.slice(cut + 1).trim();
        const found = name
          ? links.resolve(name)
          : ({ kind: "note", slug: self } as const);
        if (!found) {
          unresolved.push(name);
          return `${g.wikiBang}\\[\\[${g.wiki}\\]\\]`;
        }
        const size = /^(\d+)(?:x\d+)?$/.exec(labels.at(-1)?.trim() ?? "");
        const label = (size ? labels.slice(0, -1) : labels).join("|").trim();
        if (found.kind === "file")
          return g.wikiBang || !found.image
            ? fileLink(found, label, baseName(name), size?.[1])
            : `[${escapeLabel(label || baseName(name))}](/api/v1/files/${found.id})`;
        if (part) places++;
        return pageLink(
          found.slug,
          part,
          labels.join("|").trim() || shownAs(name, part),
        );
      }
      if (g.href === undefined) return whole;
      const url = g.href.replace(/^<|>$/g, "");
      if (/^(?:[a-z][a-z\d+.-]*:|\/|#|$)/i.test(url)) return whole;
      const cut = url.indexOf("#");
      const name = decode(cut < 0 ? url : url.slice(0, cut));
      const part = cut < 0 ? "" : decode(url.slice(cut + 1));
      const found = links.resolve(name);
      if (!found) {
        unresolved.push(name);
        return whole;
      }
      if (found.kind === "note") {
        if (part) places++;
        return `[${g.label}](/wiki/${found.slug}${part ? `#${encode(part)}` : ""})`;
      }
      const size = /^(.*?)\\?\|(\d+)(?:x\d+)?$/.exec(g.label);
      const label = g.bang && size ? size[1] : g.label;
      return g.bang && found.image
        ? `![${label}](/api/v1/files/${found.id}${size ? ` "=${size[2]}"` : ""})`
        : `[${label || (g.bang ? escapeLabel(baseName(name)) : "")}](/api/v1/files/${found.id})`;
    };
    const out = convert();
    // Only what the way back looks at needs a note of what it was.
    const back = new RegExp(`^(?:${outgoing.source})$`).exec(out);
    if (!back) return out;
    const general = toObsidian(back, links, table) ?? out;
    written.set(out, [...(written.get(out) ?? []), whole]);
    if (general !== whole) special.add(out);
    return out;
  });
  const callouts: [string, string][] = [];
  const text = convertCallouts(linked, callouts);
  const kept: Kept = {
    ...(head ? { head } : {}),
    ...(special.size
      ? {
          links: Object.fromEntries(
            [...special].map((key) => {
              const all = written.get(key) ?? [];
              return [key, new Set(all).size === 1 ? all[0] : all];
            }),
          ),
        }
      : {}),
    ...(callouts.length ? { callouts } : {}),
  };
  // PostgreSQL text cannot hold a zero byte; such a note is kept whole.
  const storable = (value: string) => value.replaceAll("\0", "\uFFFD");
  const top = details === undefined ? banner(path, readFields(note)) : "";
  const page = storable(
    top ? (text ? `${top}\n\n${text}` : top) : addDetails(text, details ?? ""),
  );
  if (details) kept.details = page.slice(storable(text).length);
  return {
    page,
    kept:
      restorePage(page, kept, links) === note
        ? kept
        : {
            head,
            ...(kept.details ? { details: kept.details } : {}),
            full: note,
          },
    unresolved,
    callouts: callouts.length,
    places,
  };
}

/** The Obsidian text of a page, also after someone changed it in Zack. */
export function restorePage(
  page: string,
  kept: Kept,
  links: Pick<Links, "noteName" | "fileName">,
) {
  let text = stripDetails(stripBanner(page), kept);
  let from = 0;
  for (const [now, before] of kept.callouts ?? []) {
    const at = text.indexOf(now, from);
    if (at < 0) continue;
    text = text.slice(0, at) + before + text.slice(at + now.length);
    from = at + before.length;
  }
  const seen = new Map<string, number>();
  const plain = text;
  text = replaceOutsideCode(plain, outgoing, (match) => {
    const [whole] = match;
    const before =
      kept.links && Object.hasOwn(kept.links, whole)
        ? kept.links[whole]
        : undefined;
    if (typeof before === "string") return before;
    if (before) {
      const nth = seen.get(whole) ?? 0;
      seen.set(whole, nth + 1);
      return before[Math.min(nth, before.length - 1)];
    }
    return toObsidian(match, links, inTable(plain, match.index)) ?? whole;
  });
  return (kept.head ?? "") + text;
}
