/**
 * Every project has a bead. Its hue is the project's own colour when one is
 * set, and otherwise a stable pick from the seven bead hues.
 */
const beads = [
  "#a78bfa", // violet
  "#6f9dff", // blue
  "#ff8fb1", // pink
  "#c8e870", // lime
  "#5fd4f5", // cyan
  "#62e6b4", // mint
] as const;
const silver = "#dfe6f5";

function hash(text: string) {
  let value = 2166136261;
  for (const char of text)
    value = Math.imul(value ^ char.charCodeAt(0), 16777619) >>> 0;
  // The low bits of FNV repeat for similar names; the middle ones spread.
  return value >>> 11;
}

type Hued = {
  slug: string;
  color?: string | null;
  tier?: string;
  parentId?: string | null;
};

/**
 * `parent` lets a subproject wear its parent's hue, so a family of projects
 * reads as one.
 */
export function projectHue(project: Hued, parent?: Hued | null): string {
  if (project.color) return project.color;
  if (parent) return projectHue(parent);
  if (project.tier === "firma") return silver;
  return beads[hash(project.slug) % beads.length] ?? silver;
}
