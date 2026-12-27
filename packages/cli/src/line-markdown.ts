import { partLimit } from "./line-text.ts";

function cut(text: string, size: number) {
  return /[\uD800-\uDBFF]/.test(text[size - 1]) ? size - 1 : size;
}

// A continuation needs a header. Empty cells keep the columns without
// repeating any of the person's text.
function tableHead(row: string, rule: string) {
  if (!row.includes("|") || !rule.includes("|")) return "";
  const cells = rule
    .trim()
    .replace(/^\||\|$/g, "")
    .split("|");
  if (!cells.every((cell) => /^:?-+:?$/.test(cell.trim()))) return "";
  return `|${" |".repeat(cells.length)}\n|${cells.map((cell) => cell.trim()).join("|")}|`;
}

/** Keep rows together and make each piece of a code block stand alone. */
export function splitMarkdown(answer: string, limit = partLimit) {
  if (limit < 2) throw new RangeError("A part must fit one character.");
  const lines = answer.replace(/\r\n?/g, "\n").split("\n");
  const parts: string[] = [];
  let part = "";
  const flush = () => {
    if (part.trim()) parts.push(part);
    part = "";
  };
  function add(line: string, continuation = "") {
    if (part.length + 1 + line.length > limit) {
      flush();
      if (continuation && continuation.length + 1 + line.length <= limit)
        part = continuation;
    }
    // Even one line may be longer than a message.
    while (line.length > limit) {
      const space = continuation ? -1 : line.lastIndexOf(" ", limit);
      const at = space >= limit / 4 ? space : cut(line, limit);
      part = line.slice(0, at);
      flush();
      line = line.slice(at + Number(at === space));
    }
    part = part ? `${part}\n${line}` : line;
  }

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const marker =
      /^[ \t]*(?:(?:[-*+]|\d{1,9}[.)])[ \t]+)*(`{3,}(?=[^`]*$)|~{3,})/.exec(
        line,
      )?.[1];
    if (marker) {
      const closes = new RegExp(
        `^[ \\t]*${marker[0]}{${marker.length},}[ \\t]*$`,
      );
      const start = ++i;
      while (i < lines.length && !closes.test(lines[i])) i++;
      const end = lines[i] ?? marker;
      const body = lines.slice(start, i).join("\n");
      const room =
        limit - line.length - Math.max(marker.length, end.length) - 2;
      if (room < 2 || body.includes(marker[0].repeat(room))) {
        // A delimiter longer than the message cannot be wrapped.
        for (const raw of lines.slice(start - 1, i + 1)) add(raw);
        continue;
      }
      let rest = body;
      let open = line;
      while (rest.length > room) {
        const newline = rest.lastIndexOf("\n", room);
        if (newline >= 0 && !rest.slice(0, newline).trim()) {
          rest = rest.slice(newline + 1);
          continue;
        }
        let at = newline < 0 ? cut(rest, room) : newline;
        // A cut can turn literal ticks at either edge into a closing fence.
        if (newline < 0) {
          const next = rest.indexOf("\n");
          const tail = rest.slice(at, next < 0 ? undefined : next);
          if (closes.test(tail)) at = cut(rest, at - 1);
          if (closes.test(rest.slice(0, at))) at = marker.length - 1;
          if (!at) at = cut(rest, room);
        }
        add(`${open}\n${rest.slice(0, at)}\n${marker}`);
        open = line.replace(/^[^`~]*/, (lead) => " ".repeat(lead.length));
        flush();
        rest = rest.slice(at + Number(newline >= 0));
      }
      add(start === i ? `${line}\n${end}` : `${open}\n${rest}\n${end}`);
      continue;
    }

    const rule = lines[i + 1] ?? "";
    const head = tableHead(line, rule);
    if (head && line.length + 1 + rule.length <= limit) {
      add(`${line}\n${rule}`);
      i++;
      while (lines[i + 1]?.includes("|")) add(lines[++i], head);
    } else add(line);
  }
  flush();
  return parts;
}
