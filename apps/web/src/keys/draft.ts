import { type Language, translator } from "@zack/i18n";
import { envFileText, parseEnvBlock } from "./env";
import { listNames } from "./model";
import { type Saved, type Step, saveSteps } from "./save";

/**
 * What the add-keys dialog shows and what its Save sends, as one object
 * that never changes: a paste or a drop makes a new draft, ticking a name
 * makes a copy. Values live here and in the write, nowhere else.
 */
export type Draft = Readonly<{
  id: number;
  /** The names of a pasted or dropped block; null while typing one key. */
  preview: Readonly<{
    names: readonly string[];
    invalid: readonly string[];
    empty: readonly string[];
    /** Names that exist already and get the new value. */
    replace: readonly string[];
  }> | null;
  values: ReadonlyMap<string, string>;
}>;

let drafts = 0;

/** The dialog as it opens: one key, typed into the masked field. */
export const blankDraft = (): Draft => ({
  id: ++drafts,
  preview: null,
  values: new Map(),
});

/** A draft of an `.env` block, or null when the text holds none. */
export function draftFrom(text: string): Draft | null {
  const { entries, invalid, empty } = parseEnvBlock(text);
  if (!entries.length && !invalid.length && !empty.length) return null;
  return {
    id: ++drafts,
    preview: { names: entries.map((e) => e.name), invalid, empty, replace: [] },
    values: new Map(entries.map((e) => [e.name, e.value])),
  };
}

/** The same draft with `name` ticked for replacing, or not. */
export const choose = (draft: Draft, name: string, on: boolean): Draft =>
  draft.preview
    ? {
        ...draft,
        preview: {
          ...draft.preview,
          replace: on
            ? [...draft.preview.replace, name]
            : draft.preview.replace.filter((n) => n !== name),
        },
      }
    : draft;

/** A dropped file as a draft, or the sentence saying why it is none. */
export async function readDraft(file: File) {
  const text = await envFileText(file);
  if (text === null) return "fileDrop.unreadable" as const;
  return draftFrom(text) ?? ("fileDrop.noKeysInFile" as const);
}

/** After a Save of `pressed`: closed if that draft is still on screen. */
export const closeIfShown = (pressed: Draft) => (shown: Draft | null) =>
  shown?.id === pressed.id ? null : shown;

/** A step that only a save of this draft can skip. */
export const stepOf = (draft: Draft, step: Step): Step => ({
  ...step,
  id: `${draft.id}:${step.id}`,
});

export type Entry = { name: string; credential: string };

/** Where a block goes and how it gets there. */
export type Target = {
  bundle: string;
  /** Whether the collection has the name already. */
  has: (name: string) => boolean;
  /** Makes the collection; only when it is new. */
  create?: (names: string[]) => Promise<unknown>;
  write: (entries: Entry[], overwrite: boolean) => Promise<unknown>;
};

/** The names a save of the draft writes: new ones and those ticked. */
export const namesToWrite = (draft: Draft, has: (name: string) => boolean) =>
  draft.preview?.names.filter(
    (n) => !has(n) || draft.preview?.replace.includes(n),
  ) ?? [];

/**
 * Saves a block draft: new names are imported, ticked ones overwritten,
 * each with the value of this draft. `saved` remembers finished steps for
 * a retry of the same draft only. Returns the names written.
 */
export async function saveDraft(
  draft: Draft,
  target: Target,
  saved: Saved,
  language: Language,
) {
  const t = translator(language);
  const { bundle, has, create, write } = target;
  const fresh = draft.preview?.names.filter((n) => !has(n)) ?? [];
  const replaced = namesToWrite(draft, has).filter(has);
  if (!fresh.length && !replaced.length)
    throw new Error(t("webKeys.nothingToSave"));
  const entries = (names: string[]) =>
    names.map((name) => ({ name, credential: draft.values.get(name) ?? "" }));
  const steps: Step[] = [];
  if (create && fresh.length)
    steps.push({
      id: `create:${bundle}`,
      done: t("webKeys.sammlungAngelegt", { bundle }),
      run: () => create(fresh),
    });
  if (fresh.length)
    steps.push({
      id: `import:${bundle}:${fresh}`,
      done: t("webKeys.savedKeys", { names: listNames(fresh, language) }),
      run: () => write(entries(fresh), false),
    });
  // Existing names stay where they are; only their value changes.
  if (replaced.length)
    steps.push({
      id: `replace:${bundle}:${replaced}`,
      done: t("webKeys.replacedKeys", {
        names: listNames(replaced, language),
      }),
      run: () => write(entries(replaced), true),
    });
  await saveSteps(
    steps.map((step) => stepOf(draft, step)),
    saved,
    language,
  );
  return [...fresh, ...replaced];
}
