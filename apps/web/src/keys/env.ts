import { fieldLimits } from "@zack/core/text-limits";
/** A name as the server stores it: SPEECH_KEY. */
export const keyName = /^[A-Z][A-Z0-9_]{0,79}$/;

export type EnvBlock = {
  entries: { name: string; value: string }[];
  /** Lines that look like NAME=… but whose name the server would refuse. */
  invalid: string[];
};

/**
 * Reads an `.env` block pasted into the browser: `NAME=value` lines, optional
 * `export`, quotes, comments and blank lines. The values stay in memory for
 * the one save that follows; nothing here renders them.
 */
export function parseEnvBlock(text: string): EnvBlock {
  const entries: EnvBlock["entries"] = [];
  const invalid: string[] = [];
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i].trim();
    if (!line || line.startsWith("#")) continue;
    const match = /^(?:export\s+)?([A-Za-z_][A-Za-z0-9_.-]*)\s*=\s?(.*)$/.exec(
      line,
    );
    if (!match) continue;
    const [, name, rest] = match;
    let value = rest.trim();
    const quote = value[0];
    if (quote === '"' || quote === "'" || quote === "`") {
      // A quoted value may run over several lines until its closing quote.
      let body = value.slice(1);
      while (!body.endsWith(quote) && i + 1 < lines.length)
        body += `\n${lines[++i]}`;
      value = body.endsWith(quote) ? body.slice(0, -1) : body;
      if (quote === '"') value = value.replace(/\\n/g, "\n");
    } else value = value.replace(/\s+#.*$/, "");
    if (!keyName.test(name)) {
      if (!invalid.includes(name)) invalid.push(name);
      continue;
    }
    const existing = entries.findIndex((entry) => entry.name === name);
    if (existing >= 0) entries.splice(existing, 1);
    entries.push({ name, value });
  }
  return { entries, invalid };
}

/** Whether pasted text is a block of several variables rather than one value. */
export function isEnvBlock(text: string) {
  const { entries, invalid } = parseEnvBlock(text);
  return entries.length + invalid.length > 1 || /\n/.test(text.trim())
    ? entries.length + invalid.length > 0
    : /^(?:export\s+)?[A-Z][A-Z0-9_]*=/.test(text.trim());
}

/** What a person types as a name, the way it is stored: "speech api key" → SPEECH_API_KEY. */
export function normalizeName(text: string) {
  return text
    .trim()
    .toUpperCase()
    .replace(/[^A-Z0-9_]+/g, "_")
    .replace(/^_+/, "")
    .slice(0, 80);
}

/** A bundle name from words: "Staging Server" → staging-server. */
export function bundleSlug(text: string) {
  return text
    .trim()
    .toLowerCase()
    .replace(/ä/g, "ae")
    .replace(/ö/g, "oe")
    .replace(/ü/g, "ue")
    .replace(/ß/g, "ss")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, fieldLimits.slug);
}
