type Mermaid = typeof import("mermaid")["default"];
export type MermaidResult = { svg: string; width: number } | { error: string };

let loading: Promise<Mermaid> | undefined;
let queue: Promise<unknown> = Promise.resolve();
let sequence = 0;
const cache = new Map<string, MermaidResult>();

/** Whose colours a diagram takes: plain black and Classic's night have their own. */
export type Ground = "light" | "dark" | "black" | "night";

/** Glass over Classic's night: nodes are tinted panes with a cool edge. */
const night = {
  darkMode: true,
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
};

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

/** The same boxes on a truly black page. */
const black = {
  ...colours(true),
  mainBkg: "#161617",
  primaryColor: "#161617",
  secondaryColor: "#1d1d1f",
  tertiaryColor: "#0d0d0e",
  clusterBkg: "#0d0d0e",
  edgeLabelBackground: "#0d0d0e",
  actorBkg: "#161617",
};

/** What <html> says (settings/view.ts), read when a diagram renders. */
function currentGround(): Ground {
  const { look, design, surface } = document.documentElement.dataset;
  if (look === "light") return "light";
  if (surface === "plain") return "black";
  return design === "classic" ? "night" : "dark";
}

/** Mermaid is large; it loads the first time a diagram scrolls into view. */
function load() {
  loading ??= import("mermaid").then(({ default: mermaid }) => mermaid);
  return loading;
}

/** Mermaid keeps one global configuration; set it for the ground before each render. */
function configure(mermaid: Mermaid, ground: Ground, flow = false) {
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
      ...(ground === "night"
        ? night
        : ground === "black"
          ? black
          : colours(ground === "dark")),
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
  ground: Ground = currentGround(),
): Promise<MermaidResult> {
  const key = `${ground}\n${source}`;
  const cached = cache.get(key);
  if (cached) return Promise.resolve(cached);
  const job = queue.then(async (): Promise<MermaidResult> => {
    const mermaid = await load();
    configure(mermaid, ground);
    let result: MermaidResult;
    try {
      const parsed = await mermaid.parse(source);
      if (parsed.diagramType.startsWith("flowchart"))
        configure(mermaid, ground, true);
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
