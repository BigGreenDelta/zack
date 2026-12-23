import { useEffect } from "react";

/**
 * Liquid glass, the part CSS cannot say: the rim of a pane bends what lies
 * behind it, like a thick sheet of glass. For every element marked
 * `data-lens` a displacement map is drawn once per size (the surface normals
 * near its edge) and used in its `backdrop-filter`. Only Chromium filters a
 * backdrop with SVG; elsewhere the pane keeps the plain blur from styles.css.
 *
 * The same root moves the light on metal keys and shifts the metal behind the
 * glass by a few pixels with the pointer.
 */

const SVG = "http://www.w3.org/2000/svg";
const maps = new Map<string, string>();
let defs: SVGSVGElement | null = null;

/** Whether this browser refracts a backdrop: Blink does, others ignore it. */
function refracts() {
  return (
    typeof navigator !== "undefined" &&
    "userAgentData" in navigator &&
    CSS.supports("backdrop-filter", "url(#a)") &&
    !window.matchMedia("(prefers-reduced-transparency: reduce)").matches
  );
}

/** How wide the bent rim is, at most. */
const BAND = 26;

/** The id of the filter for a pane of this size and corner radius. */
function lens(width: number, height: number, radius: number) {
  const key = `${width}x${height}x${radius}`;
  const known = maps.get(key);
  if (known) return known;
  const step = width * height > 160_000 ? 3 : 2;
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(8, Math.round(width / step));
  canvas.height = Math.max(8, Math.round(height / step));
  const context = canvas.getContext("2d");
  if (!context) return null;
  const image = context.createImageData(canvas.width, canvas.height);
  const band = Math.min(BAND, height / 2.2, width / 2.2);
  const halfX = width / 2;
  const halfY = height / 2;
  const corner = Math.min(radius, halfX, halfY);
  for (let row = 0; row < canvas.height; row++)
    for (let column = 0; column < canvas.width; column++) {
      const x = ((column + 0.5) * width) / canvas.width - halfX;
      const y = ((row + 0.5) * height) / canvas.height - halfY;
      const alongX = Math.abs(x) - (halfX - corner);
      const alongY = Math.abs(y) - (halfY - corner);
      // The way to the nearest edge, and how far it is.
      let normalX = 0;
      let normalY = 0;
      let depth: number;
      if (alongX > 0 && alongY > 0) {
        const length = Math.hypot(alongX, alongY) || 1;
        depth = corner - length;
        normalX = alongX / length;
        normalY = alongY / length;
      } else if (alongX > alongY) {
        depth = corner - alongX;
        normalX = 1;
      } else {
        depth = corner - alongY;
        normalY = 1;
      }
      const bend = Math.max(0, 1 - Math.max(0, depth) / band) ** 3;
      const at = (row * canvas.width + column) * 4;
      image.data[at] = 128 - Math.sign(x) * normalX * bend * 127;
      image.data[at + 1] = 128 - Math.sign(y) * normalY * bend * 127;
      image.data[at + 2] = 128;
      image.data[at + 3] = 255;
    }
  context.putImageData(image, 0, 0);

  if (!defs) {
    defs = document.createElementNS(SVG, "svg");
    defs.setAttribute("width", "0");
    defs.setAttribute("height", "0");
    defs.setAttribute("aria-hidden", "true");
    defs.style.position = "absolute";
    document.body.append(defs);
  }
  const id = `lens-${maps.size}`;
  const filter = document.createElementNS(SVG, "filter");
  const box = { x: "0", y: "0", width: `${width}`, height: `${height}` };
  for (const [name, value] of Object.entries({
    id,
    ...box,
    filterUnits: "userSpaceOnUse",
    "color-interpolation-filters": "sRGB",
  }))
    filter.setAttribute(name, value);
  const map = document.createElementNS(SVG, "feImage");
  for (const [name, value] of Object.entries({
    ...box,
    href: canvas.toDataURL(),
    preserveAspectRatio: "none",
    result: "map",
  }))
    map.setAttribute(name, value);
  const bend = document.createElementNS(SVG, "feDisplacementMap");
  for (const [name, value] of Object.entries({
    in: "SourceGraphic",
    in2: "map",
    scale: `${Math.round(band * 3.2)}`,
    xChannelSelector: "R",
    yChannelSelector: "G",
  }))
    bend.setAttribute(name, value);
  filter.append(map, bend);
  defs.append(filter);
  maps.set(key, id);
  return id;
}

/** Old sizes are forgotten once this many were drawn (a window being resized). */
const MOST = 60;

function bend(element: HTMLElement) {
  if (element.dataset.lens === undefined) return;
  const width = Math.round(element.offsetWidth);
  const height = Math.round(element.offsetHeight);
  if (width < 24 || height < 24) return;
  if (maps.size > MOST) {
    maps.clear();
    defs?.replaceChildren();
    for (const other of document.querySelectorAll<HTMLElement>("[data-lens]"))
      if (other !== element) queueMicrotask(() => bend(other));
  }
  const radius = Number.parseFloat(
    getComputedStyle(element).borderTopLeftRadius,
  );
  const id = lens(width, height, Math.round(radius) || 0);
  if (!id) return;
  const blur = element.dataset.lens === "clear" ? 3 : 8;
  element.style.backdropFilter = `blur(${blur}px) url(#${id}) saturate(1.5) brightness(var(--glass-light))`;
}

/** Bends the rim of every `data-lens` pane and keeps up with their sizes. */
function watchPanes() {
  if (!refracts()) return () => {};
  const sizes = new ResizeObserver((entries) => {
    for (const { target } of entries) bend(target as HTMLElement);
  });
  const watched = new WeakSet<Element>();
  const find = (root: ParentNode) => {
    for (const pane of root.querySelectorAll("[data-lens]"))
      if (!watched.has(pane)) {
        watched.add(pane);
        sizes.observe(pane);
      }
  };
  find(document);
  const added = new MutationObserver((changes) => {
    for (const { type, target, addedNodes } of changes) {
      // The next card of the pile comes to the top, or leaves it.
      if (type === "attributes") {
        const pane = target as HTMLElement;
        if (pane.dataset.lens !== undefined) {
          watched.add(pane);
          sizes.observe(pane);
          bend(pane);
        } else pane.style.backdropFilter = "";
      }
      for (const node of addedNodes)
        if (node instanceof Element && node.parentNode) find(node.parentNode);
    }
  });
  added.observe(document.body, {
    childList: true,
    subtree: true,
    attributeFilter: ["data-lens"],
  });
  return () => {
    sizes.disconnect();
    added.disconnect();
    // The sheet of the other design says what its panes look like.
    for (const pane of document.querySelectorAll<HTMLElement>("[data-lens]"))
      pane.style.backdropFilter = "";
  };
}

/** The pointer is a lamp: it lights metal keys and moves the metal behind. */
function followPointer() {
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches)
    return () => {};
  let frame = 0;
  const onMove = (event: PointerEvent) => {
    if (frame || event.pointerType === "touch") return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      const backdrop = document.querySelector<HTMLElement>(".backdrop");
      if (backdrop)
        backdrop.style.transform = `translate(${((0.5 - event.clientX / innerWidth) * 24).toFixed(1)}px, ${((0.5 - event.clientY / innerHeight) * 16).toFixed(1)}px)`;
      for (const key of document.querySelectorAll<HTMLElement>("[data-key]")) {
        const box = key.getBoundingClientRect();
        key.style.setProperty("--mx", `${event.clientX - box.left}px`);
        key.style.setProperty("--my", `${event.clientY - box.top}px`);
      }
    });
  };
  window.addEventListener("pointermove", onMove, { passive: true });
  return () => {
    window.removeEventListener("pointermove", onMove);
    cancelAnimationFrame(frame);
    const backdrop = document.querySelector<HTMLElement>(".backdrop");
    if (backdrop) backdrop.style.transform = "";
  };
}

/** Mount once, in the app's frame. Classic's glass is flat and
 * a plain surface has none: `on` is false. */
export function useLens(on: boolean) {
  useEffect(() => {
    if (!on) return;
    const stopPanes = watchPanes();
    const stopPointer = followPointer();
    return () => {
      stopPanes();
      stopPointer();
    };
  }, [on]);
}
