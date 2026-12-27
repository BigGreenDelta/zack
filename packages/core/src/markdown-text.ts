import { Marked, type Token, type TokenizerObject, type Tokens } from "marked";

// A key in prose is only a candidate. Skip handles, URLs and compound words.
export const textReference =
  /(?<![\p{L}\p{N}_@./#-])(?:Z|[a-z][a-z0-9]{1,9})-\d{1,10}(?![\p{L}\p{N}_@-]|\.[\p{L}\p{N}])/giu;

// Keep original offsets for the editor, including keys after a URL.
export function textReferences(text: string) {
  return text
    .replace(/(?:https?:\/\/|www\.)[^\s<>]+/giu, (url) =>
      " ".repeat(url.length),
    )
    .matchAll(textReference);
}

function literal(raw: string): Tokens.Text {
  return { type: "text", raw, text: raw };
}

// Each Tiptap manager registers its own extensions on the instance it gets.
// Never install comment rules on the shared Markdown parser for pages.
export function commentMarked() {
  return new Marked({ gfm: true }).use({
    // Marked types each override as returning only the original token kind.
    // The lexer also accepts text and paragraph tokens in these positions.
    tokenizer: {
      emStrong(src, _masked, prev) {
        const name = /^__[\p{L}\p{N}_]+__(?![\p{L}\p{N}_])/u.exec(src);
        if (name) return literal(name[0]);
        if (prev && /\d/.test(prev) && /^\*\d/.test(src)) return literal("*");
        return false;
      },
      autolink(src) {
        const match = this.rules.inline.autolink.exec(src);
        return match?.[2] === "@" ? literal(match[0]) : false;
      },
      codespan(src) {
        const match = this.rules.inline.code.exec(src);
        return match && /^\s|\s$/.test(match[2]) ? literal(match[0]) : false;
      },
      lheading(src) {
        const match = this.rules.block.lheading.exec(src);
        if (!match) return false;
        // Start the paragraph rule at the underline so even "---" stays
        // on its own line in the text, along with any following signature.
        const start = match[1].length + 1;
        const tail = this.rules.block.paragraph.exec(src.slice(start));
        const raw = src.slice(0, start + (tail?.[0].length ?? match[2].length));
        return {
          type: "paragraph",
          raw,
          text: raw,
          tokens: this.lexer.inline(raw),
        };
      },
    } as TokenizerObject,
  });
}

const reader = commentMarked();

export function markdownBlocks(source: string) {
  const text = source.replace(/\r\n?/g, "\n");
  const tokens = reader.lexer(text);
  // Marked can duplicate a list marker in a quote with a lazy continuation.
  // Its consumed length is correct even when its reconstructed text is not.
  let at = 0;
  for (const token of tokens) {
    const end = at + token.raw.length;
    token.raw = text.slice(at, end);
    at = end;
  }
  return tokens;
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
        const text = words([token]);
        return text + (/\n+$/.exec(token.raw)?.[0] ?? "");
      })
      .join("");
  } catch {
    return source;
  }
}
