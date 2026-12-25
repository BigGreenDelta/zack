/**
 * A new project is hidden until somebody shares it. The people of the demo and
 * of the replays work together: Everyone gets Edit in each of their projects.
 */
export async function shareDemo(
  setLevel: (input: {
    group: string;
    project: string;
    level: "edit";
    openToEveryone: true;
  }) => Promise<unknown>,
  projects: { slug: string; parent?: string }[],
) {
  // A subproject follows its parent.
  for (const { slug, parent } of projects)
    if (!parent)
      await setLevel({
        group: "Everyone",
        project: slug,
        level: "edit",
        openToEveryone: true,
      });
}
