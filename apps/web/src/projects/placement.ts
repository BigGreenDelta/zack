import type { Project } from "../tasks/model";

export type Placement = "before" | "inside" | "after";
export function planPlacement(
  list: Project[],
  source: Project,
  target: Project,
  place: Placement,
) {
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
  const moved = { ...source, tier: target.tier, parentId: parent?.id ?? null };
  ordered.splice(at + (place === "before" ? 0 : 1), 0, moved);
  return {
    ordered: ordered.filter((p) => p !== source),
    input: {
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
export async function savePlacement(id: string, write: () => Promise<void>) {
  if (!canLiftProject(id)) return;
  saving.add(id);
  try {
    await write();
  } finally {
    saving.delete(id);
  }
}
