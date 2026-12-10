import type { Project } from "../tasks/model";

export type Placement = "before" | "inside" | "after";
export function planPlacement(
  list: Project[],
  source: Project,
  target: Project | null,
  place: Placement,
) {
  if (!target) {
    return {
      ordered: list.map((p) =>
        p.id === source.id ? { ...p, parentId: null } : p,
      ),
      input: { slug: source.slug, parent: null },
    };
  }
  const parent =
    place === "inside" ? target : list.find((p) => p.id === target.parentId);
  if (
    source.id === target.id ||
    parent?.id === source.id ||
    parent?.parentId ||
    (parent && list.some((p) => p.parentId === source.id))
  )
    return { refused: "webProjects.moveDepth" } as const;
  if (place !== "inside" && target.parentId && !parent)
    return { refused: "webProjects.moveHidden" } as const;
  const siblings = list.filter(
    (p) =>
      p.id !== source.id &&
      p.parentId === (parent?.id ?? null) &&
      p.tier === target.tier,
  );
  const anchor = place === "inside" ? siblings.at(-1) : target;
  const at = anchor ? list.indexOf(anchor) : list.indexOf(target);
  const ordered = [...list];
  const focus =
    source.focus && target.tier !== "produkt" ? { focus: null } : {};
  const moved = {
    ...source,
    ...focus,
    tier: target.tier,
    parentId: parent?.id ?? null,
  };
  ordered.splice(at + (place === "before" ? 0 : 1), 0, moved);
  return {
    ordered: ordered.filter((p) => p !== source),
    input: {
      ...focus,
      slug: source.slug,
      parent: parent?.slug ?? null,
      tier: target.tier,
      ...(anchor
        ? place === "before"
          ? { before: anchor.slug }
          : { after: anchor.slug }
        : { sort: 0 }),
    },
  };
}

const saving = new Set<string>();
export const canLiftProject = (id: string) =>
  !id.startsWith("temp-") && !saving.has(id);
let settled = Promise.resolve();
export function queuePlacement<T>(write: () => Promise<T>) {
  const result = settled.then(write);
  settled = result.then(
    () => {},
    () => {},
  );
  return result;
}
export async function savePlacement<T>(id: string, write: () => Promise<T>) {
  if (!canLiftProject(id)) return;
  saving.add(id);
  try {
    return await queuePlacement(write);
  } finally {
    saving.delete(id);
  }
}
