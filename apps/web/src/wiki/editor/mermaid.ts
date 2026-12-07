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
      fontFamily: '"Inter Variable", ui-sans-serif, system-ui, sans-serif',
      themeVariables: {
        darkMode: true,
        fontSize: "14px",
        background: "#101319",
        mainBkg: "#161a22",
        primaryColor: "#161a22",
        primaryTextColor: "#f2f4f7",
        primaryBorderColor: "#3a404a",
        secondaryColor: "#1b2029",
        tertiaryColor: "#101319",
        lineColor: "#6b7280",
        textColor: "#a3a9b5",
        nodeBorder: "#3a404a",
        clusterBkg: "#0d1015",
        clusterBorder: "#2a2f37",
        edgeLabelBackground: "#101319",
        noteBkgColor: "#1b2029",
        noteTextColor: "#f2f4f7",
        noteBorderColor: "#3a404a",
        actorBkg: "#161a22",
        actorBorder: "#3a404a",
        actorTextColor: "#f2f4f7",
        signalColor: "#a3a9b5",
        signalTextColor: "#f2f4f7",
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
