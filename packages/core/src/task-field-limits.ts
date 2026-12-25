/** Limits of custom task fields; safe to load in the browser. */
export const taskFieldLimits = {
  /** Fields in use in one project. */
  fields: 30,
  /** Fields in one project with the archived ones. */
  total: 100,
  choices: 50,
  name: 60,
  choice: 80,
  text: 500,
} as const;
