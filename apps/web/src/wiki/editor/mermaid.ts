type Mermaid = typeof import("mermaid")["default"];
export type MermaidResult = { svg: string } | { error: string };

let loading: Promise<Mermaid> | undefined;
let queue: Promise<unknown> = Promise.resolve();
let sequence = 0;
const cache = new Map<string, MermaidResult>();

/** Mermaid is large; it loads the first time a diagram scrolls into view. */
function load() {
  loading ??= import("mermaid").then(({ default: mermaid }) => {
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: "strict",
      theme: "base",
      look: "classic",
      fontFamily:
        '"Instrument Sans Variable", ui-sans-serif, system-ui, sans-serif',
      themeCSS:
        ".node rect{rx:10px;ry:10px}.edgeLabel{font-size:12.5px}.cluster rect{rx:14px;ry:14px}",
      // Glass over the night: nodes are tinted panes with a cool edge.
      themeVariables: {
        darkMode: true,
        fontSize: "14.5px",
        background: "transparent",
        mainBkg: "#1c2242",
        primaryColor: "#1c2242",
        primaryTextColor: "#f6f8fc",
        primaryBorderColor: "#5f77c4",
        secondaryColor: "#231f45",
        tertiaryColor: "#12162c",
        lineColor: "#8ea5e8",
        textColor: "#c9d2ec",
        nodeBorder: "#5f77c4",
        clusterBkg: "#10142a",
        clusterBorder: "#39447a",
        edgeLabelBackground: "#12162c",
        noteBkgColor: "#231f45",
        noteTextColor: "#f6f8fc",
        noteBorderColor: "#6d5fc4",
        actorBkg: "#1c2242",
        actorBorder: "#5f77c4",
        actorTextColor: "#f6f8fc",
        signalColor: "#c9d2ec",
        signalTextColor: "#f6f8fc",
      },
    });
    return mermaid;
  });
  return loading;
}

function message(error: unknown) {
  const text = error instanceof Error ? error.message : String(error);
  return (
    text.split("\n").slice(0, 3).join("\n").trim() || "Diagramm fehlerhaft."
  );
}

/**
 * Renders one diagram. Renders run one after another (Mermaid keeps global
 * state) and results are cached by source text.
 */
export function renderMermaid(source: string): Promise<MermaidResult> {
  const cached = cache.get(source);
  if (cached) return Promise.resolve(cached);
  const job = queue.then(async (): Promise<MermaidResult> => {
    const mermaid = await load();
    let result: MermaidResult;
    try {
      await mermaid.parse(source);
      const { svg } = await mermaid.render(
        `zack-mermaid-${++sequence}`,
        source,
      );
      result = { svg };
    } catch (error) {
      result = { error: message(error) };
    }
    if (cache.size > 100) cache.clear();
    cache.set(source, result);
    return result;
  });
  queue = job.catch(() => undefined);
  return job;
}
