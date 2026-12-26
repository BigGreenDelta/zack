import { Marked, type Token, type Tokens } from "marked";

const reader = new Marked({ gfm: true });

/** Keep the raw lines for spacing. Never run the HTML renderer. */
export function markdownBlocks(source: string) {
  return reader.lexer(source);
}

// A pasted calculation is much more likely than italics between digits.
export function literalMath(text: string) {
  return text.replace(/(?<=\d)\*(?=\d)/g, "\\*");
}

function words(tokens: Token[]): string {
  return tokens
    .map((token): string => {
      switch (token.type) {
        case "br":
          return "\n";
        case "hr":
        case "def":
          return "";
        case "list":
          return (token as Tokens.List).items
            .map((item) => words(item.tokens))
            .join("\n");
        case "table": {
          const table = token as Tokens.Table;
          return [table.header, ...table.rows]
            .map((row) => row.map((cell) => words(cell.tokens)).join(" · "))
            .join("\n");
        }
        case "html":
          return token.raw;
        default:
          return "tokens" in token && token.tokens
            ? words(token.tokens)
            : "text" in token
              ? token.text
              : token.raw;
      }
    })
    .join("");
}

/** One text run for line-clamped cards, history excerpts and system pushes. */
export function markdownText(source: string) {
  try {
    return markdownBlocks(source)
      .map((token) => {
        if (token.type === "space") return token.raw;
        if (token.type === "heading" && !token.text) return token.raw;
        if (token.type === "code" && token.codeBlockStyle === "indented")
          return token.raw;
        const text =
          token.type === "paragraph" && /\d\*\d/.test(token.raw)
            ? words(reader.Lexer.lexInline(literalMath(token.text)))
            : words([token]);
        return text + (/\n+$/.exec(token.raw)?.[0] ?? "");
      })
      .join("");
  } catch {
    return source;
  }
}
