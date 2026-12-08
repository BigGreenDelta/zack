/**
 * How a project gets its identifier. Pure, so the web client and the server
 * derive the same values.
 */

/** A slug from a German name: "Kanzlei Müller & Söhne" → "kanzlei-mueller-soehne". */
export function slugify(name: string) {
  return (
    name
      .toLowerCase()
      .replace(/ä/g, "ae")
      .replace(/ö/g, "oe")
      .replace(/ü/g, "ue")
      .replace(/ß/g, "ss")
      .normalize("NFKD")
      .replace(/[̀-ͯ]/g, "")
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 60)
      .replace(/-+$/, "") || "projekt"
  );
}

/** The first of `base`, `base-2`, `base-3` … that is not taken. */
export function freeSlug(base: string, taken: ReadonlySet<string>) {
  let slug = base;
  for (let n = 2; taken.has(slug); n++) slug = `${base}-${n}`;
  return slug;
}

/** Two names mean the same project when they differ only in case and spacing. */
export function sameProjectName(a: string, b: string) {
  const key = (text: string) => text.toLowerCase().replace(/\s+/g, " ").trim();
  return key(a) === key(b);
}
