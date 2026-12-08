import { pickProjectColor, projectColors } from "@zack/core/project-identity";

/**
 * Every project has a bead. The server gives a new top-level project a
 * colour no other active one wears (`@zack/core/project-identity`); people
 * can change it in the project's settings. Projects from before that have no
 * colour and get the next free bead in list order. A subproject wears a
 * lighter or deeper shade of its parent's hue: one family, not one colour.
 */
export { projectColors };

const shades = [
  "color-mix(in oklab, {h} 62%, #fff)",
  "color-mix(in oklab, {h} 72%, #04050b)",
  "color-mix(in oklab, {h} 40%, #fff)",
  "color-mix(in oklab, {h} 55%, #04050b)",
] as const;

/** The shade of `parentHue` for the `index`-th subproject. */
export function familyHue(parentHue: string, index: number) {
  return (shades[index % shades.length] ?? shades[0]).replace("{h}", parentHue);
}

type Hued = {
  id: string;
  color?: string | null;
  parentId?: string | null;
};

/**
 * The hue of every project in `list` (active projects in display order), by
 * id. Explicit colours win; uncoloured top-level projects take the next bead
 * nobody wears; subprojects take a shade of their parent.
 */
export function projectHues(list: Hued[]) {
  const hues = new Map<string, string>();
  const used = list.filter((p) => !p.parentId).map((p) => p.color ?? null);
  for (const project of list) {
    if (project.parentId) continue;
    const hue = project.color ?? pickProjectColor(used);
    if (!project.color) used.push(hue);
    hues.set(project.id, hue);
  }
  const siblings = new Map<string, number>();
  for (const project of list) {
    if (!project.parentId) continue;
    const index = siblings.get(project.parentId) ?? 0;
    siblings.set(project.parentId, index + 1);
    const parent = hues.get(project.parentId);
    hues.set(
      project.id,
      project.color ??
        (parent ? familyHue(parent, index) : pickProjectColor(used)),
    );
  }
  return hues;
}
