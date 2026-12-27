/** One line of the choice editor; `was` is its stored name, if it has one. */
export type ChoiceRow = { id: number; was?: string; name: string };

export const choiceRows = (choices: string[]): ChoiceRow[] =>
  choices.map((name, id) => ({ id, was: name, name }));

/** What `field.update` needs to turn the stored choices into these rows. */
export function choiceChanges(before: string[], rows: ChoiceRow[]) {
  const kept = rows
    .map((row) => ({ ...row, name: row.name.trim() }))
    .filter(({ name }) => name);
  const choices = kept.map(({ name }) => name);
  const renames = kept.flatMap(({ was, name }) =>
    was !== undefined && was !== name ? [[was, name]] : [],
  );
  return {
    choices,
    distinct:
      new Set(choices.map((name) => name.toLowerCase())).size ===
      choices.length,
    removed: before.filter((name) => !kept.some(({ was }) => was === name)),
    changes: {
      ...(renames.length
        ? {
            renameChoices: Object.fromEntries(renames) as Record<
              string,
              string
            >,
          }
        : {}),
      ...(choices.join("\n") !== before.join("\n") ? { choices } : {}),
    },
  };
}

export function groupingChoices(line: string) {
  const { choices, distinct } = choiceChanges([], choiceRows(line.split(",")));
  const problem = !choices.length
    ? "fields.choicesMissing"
    : distinct
      ? null
      : "fields.choicesDistinct";
  return { choices, problem } as const;
}
