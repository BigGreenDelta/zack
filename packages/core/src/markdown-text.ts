import { Marked, type Token, type Tokens } from "marked";

const reader = new Marked({ gfm: true });

// Protect only complete inline tokens. A filename inside a link target
// or a backtick inside a longer code fence must stay untouched.
function literalMarkers(token: Token) {
  if (token.type !== "paragraph") return token.raw;
  const { tokens } = token as Tokens.Paragraph;
  const text = tokens
    .map(({ type, raw }, i) => {
      if (type === "link" && /^<[^\s<>:@]+@[^\s<>]+>$/.test(raw))
        return `\\${raw}`;
      if (
        type === "strong" &&
        raw.startsWith("__") &&
        /^\.[\p{L}\p{N}_]/u.test(tokens[i + 1]?.raw ?? "")
      )
        return raw.replaceAll("_", "\\_");
      if (type === "codespan" && /^`[^`]*`$/.test(raw) && /^`\s|\s`$/.test(raw))
        return raw.replaceAll("`", "\\`");
      return raw;
    })
    .join("");
  return text + token.raw.slice(token.text.length);
}

/** Keep the raw lines for spacing. Never run the HTML renderer. */
export function markdownBlocks(source: string) {
  let tokens = reader.lexer(source);
  if (/__\.|\s`|`\s|<[^\s<>:@]+@/.test(source)) {
    const protectedSource = tokens.map(literalMarkers).join("");
    if (protectedSource !== source) {
      source = protectedSource;
      tokens = reader.lexer(source);
    }
  }
  if (!/^[ \t>]*[-=]+[ \t]*$/m.test(source)) return tokens;
  // Escape only setext underlines. A quoted signature has a prefix the
  // lexer removes, so find its original line by counting block breaks.
  const lines = source.split(/\r\n?|\n/);
  let changed = false;
  function visit(blocks: Token[], line: number) {
    for (const block of blocks) {
      if (block.type === "heading" && !/^ {0,3}#/.test(block.raw)) {
        const at = line + block.text.split("\n").length;
        if (lines[at]) {
          lines[at] = lines[at].replace(
            /^([ \t>]*)([-=])(?=[-=]*[ \t]*$)/,
            "$1\\$2",
          );
          changed = true;
        }
      } else if (block.type === "list") visit(block.items, line);
      else if (block.type === "blockquote" || block.type === "list_item")
        visit(block.tokens ?? [], line);
      line += block.raw.split("\n").length - 1;
    }
  }
  visit(tokens, 0);
  return changed ? reader.lexer(lines.join("\n")) : tokens;
}

// A pasted calculation is much more likely than italics between digits.
export function literalMath(text: string) {
  return text.replace(/(?<=\d)\*(?=\d)/g, "\\*");
}

function words(tokens: Token[]): string {
  return tokens
    .map((token, index): string => {
      switch (token.type) {
        case "br":
          return "\n";
        case "hr":
        case "def":
          return "";
        case "code":
          return (index ? "\n" : "") + token.text;
        case "blockquote":
          return (index ? "\n" : "") + words(token.tokens ?? []);
        case "list": {
          const list = token as Tokens.List;
          const items = list.items.map((item, i) => {
            const prefix = list.ordered ? `${Number(list.start) + i}. ` : "";
            return prefix + words(item.tokens);
          });
          return (index ? "\n" : "") + items.join("\n");
        }
        case "table": {
          const table = token as Tokens.Table;
          return [table.header, ...table.rows]
            .map((row) => row.map((cell) => words(cell.tokens)).join(" · "))
            .join("\n");
        }
        case "html":
          return token.raw;
        case "text":
          if (token.tokens) return words(token.tokens);
          return token.text
            .replaceAll("&lt;", "<")
            .replaceAll("&gt;", ">")
            .replaceAll("&quot;", '"')
            .replaceAll("&amp;", "&");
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
