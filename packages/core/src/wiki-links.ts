/**
 * The wiki pages a Markdown body links to, read from the stored text:
 * inline links `[Text](/wiki/slug)`, reference definitions
 * `[ref]: /wiki/slug` and autolinks `<https://…/wiki/slug>`. Absolute links
 * count only when they point at this workspace (`origin`). Text inside code
 * spans and code blocks is not a link.
 */
export function wikiLinks(markdown: string, origin?: string): Set<string> {
  const text = markdown
    .replace(
      /^ {0,3}(`{3,}|~{3,})[^\n]*\n[\s\S]*?(?:^ {0,3}\1[`~]*[ \t]*$|(?![\s\S]))/gm,
      "",
    )
    .replace(/(`+)(?!`)[\s\S]*?[^`]\1(?!`)/g, "");
  const host = origin?.replace(/\/+$/, "").toLowerCase();
  const slugs = new Set<string>();
  const link =
    /(?:\]\(\s*<?|^ {0,3}\[[^\]\n]+\]:[ \t]*<?|<)(https?:\/\/[^\s/<>()]+)?\/wiki\/([a-z0-9][a-z0-9-]{0,79})(?=[\s>)#?"']|$)/gim;
  for (const [, absolute, slug] of text.matchAll(link)) {
    if (absolute && absolute.toLowerCase() !== host) continue;
    slugs.add(slug.toLowerCase());
  }
  return slugs;
}
