import guide from "../../../../docs/integrations/meetings-setup.md?raw";

/**
 * The short setup list for people, read from the same guide the agent
 * playbook lives in, so the two never drift apart.
 */
export function setupSteps(platform: "Google Workspace" | "Slack huddles") {
  const section =
    guide.split(/^## /m).find((part) => part.startsWith(platform)) ?? "";
  return [...section.matchAll(/^\*\*Du:\*\* (.+(?:\n(?!\n).+)*)/gm)].map(
    ([, line]) => line.replace(/\s*\n\s*/g, " ").trim(),
  );
}
