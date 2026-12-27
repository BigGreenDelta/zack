export function askInstruction(path: string) {
  return [
    `Only if a choice blocks the work, write 1 to 4 questions as JSON to ${path} (4096 bytes total), then finish. Do not repeat them in the answer. Never ask for secrets, tool permissions or choices you can safely make.`,
    '[{"prompt":"Which day?","options":[{"label":"Today"},{"label":"Tomorrow"}]}]',
    "Use 2 to 8 distinct labels (60 characters each). Prompt up to 800. Optional header up to 64, description per option up to 100, multiple: true for several choices.",
  ].join("\n");
}
