import type { ShownLook } from "../../settings/look";

type Mermaid = typeof import("mermaid")["default"];
export type MermaidResult = { svg: string; width: number } | { error: string };

let loading: Promise<Mermaid> | undefined;
let queue: Promise<unknown> = Promise.resolve();
let sequence = 0;
const cache = new Map<string, MermaidResult>();

/** Flat boxes in the page's own colours. */
const colours = (dark: boolean) => {
  const text = dark ? "#f2f3f5" : "#17181b";
  const box = dark ? "#26292f" : "#ffffff";
  const edge = dark ? "#5a616a" : "#b9bfc8";
  const ground = dark ? "#16181c" : "#ffffff";
  const note = dark ? "#3a3226" : "#fbf3db";
  const noteEdge = dark ? "#6b5a2e" : "#e9d9a8";
  return {
    darkMode: dark,
    mainBkg: box,
    primaryColor: box,
    primaryTextColor: text,
    primaryBorderColor: edge,
    secondaryColor: dark ? "#2c2f36" : "#eef0f3",
    tertiaryColor: ground,
    lineColor: dark ? "#989fa9" : "#838b95",
    textColor: text,
    nodeBorder: edge,
    clusterBkg: dark ? "#1c1f24" : "#eef0f3",
    clusterBorder: edge,
    edgeLabelBackground: ground,
    noteBkgColor: note,
    noteTextColor: text,
    noteBorderColor: noteEdge,
    actorBkg: box,
    actorBorder: edge,
    actorTextColor: text,
    signalColor: text,
    signalTextColor: text,
  };
};

/** The look on <html> (settings/look.ts), read when a diagram renders. */
function currentLook(): ShownLook {
  const look = document.documentElement.dataset.look;
  return look === "light" ? "light" : "dark";
}

/** Mermaid is large; it loads the first time a diagram scrolls into view. */
function load() {
  loading ??= import("mermaid").then(({ default: mermaid }) => mermaid);
  return loading;
}

/** Mermaid keeps one global configuration; set it for the look before each render. */
function configure(mermaid: Mermaid, look: ShownLook, flow = false) {
  mermaid.initialize({
    startOnLoad: false,
    ...(flow && { htmlLabels: false }),
    flowchart: {
      useMaxWidth: false,
      nodeSpacing: 24,
      rankSpacing: 25,
      padding: 8,
    },
    securityLevel: "strict",
    theme: "base",
    look: "classic",
    fontFamily:
      '"Instrument Sans Variable", ui-sans-serif, system-ui, sans-serif',
    // Mermaid lets half of the line through its edge labels.
    themeCSS: `.edgeLabel rect,.edgeLabel .background{opacity:1!important}${".node rect{rx:10px;ry:10px}.edgeLabel{font-size:12.5px}.cluster rect{rx:14px;ry:14px}"}`,
    themeVariables: {
      fontSize: "14.5px",
      background: "transparent",
      ...colours(look === "dark"),
    },
  });
}

function message(error: unknown) {
  const text = error instanceof Error ? error.message : String(error);
  return text.split("\n").slice(0, 3).join("\n").trim();
}

/**
 * Renders one diagram. Renders run one after another (Mermaid keeps global
 * state) and results are cached by source text.
 */
export function renderMermaid(
  source: string,
  look: ShownLook = currentLook(),
): Promise<MermaidResult> {
  const key = `${look}\n${source}`;
  const cached = cache.get(key);
  if (cached) return Promise.resolve(cached);
  const job = queue.then(async (): Promise<MermaidResult> => {
    const mermaid = await load();
    configure(mermaid, look);
    let result: MermaidResult;
    try {
      const parsed = await mermaid.parse(source);
      if (parsed.diagramType.startsWith("flowchart"))
        configure(mermaid, look, true);
      const { svg } = await mermaid.render(
        `zack-mermaid-${++sequence}`,
        source,
      );
      const root = new DOMParser().parseFromString(
        svg,
        "image/svg+xml",
      ).documentElement;
      const width = Number(
        root.getAttribute("viewBox")?.trim().split(/\s+/)[2],
      );
      result = { svg, width };
    } catch (error) {
      result = { error: message(error) };
    }
    if (cache.size > 100) cache.clear();
    cache.set(key, result);
    return result;
  });
  queue = job.catch(() => undefined);
  return job;
}
