/**
 * How large a file may be. This fork's own numbers, in one place (see
 * docs/OURS.md); safe to load in the browser and the CLI. The database checks
 * the first one too: raising it needs a new file in db/migrations-ours.
 */
const mb = 1024 * 1024;

/** A file attached to a page or a task. */
export const maxFileSize = 50 * mb;

/** Ten incoming documents of 20 MiB, or the same total in a reply. */
export const maxLineSetSize = 200 * mb;

export type LineFileSet = { n: number; of: number };
export const fileAnswerRef = (id: string, set?: LineFileSet) =>
  set && set.n > 1 ? `${id}.file.${set.n}` : `${id}.file`;

/** A recording to transcribe: it goes to a model provider as a whole. */
export const maxVoiceSize = 10 * mb;

/** The time one transfer may take, at about 1.5 Mbit/s for the largest file. */
export const fileTransferMs = 5 * 60_000;

/** How long to retry a file while the other end of the line reconnects. */
export const lineFileWaitMs = 2 * 60_000;

/** The web app translates this text (apps/web/src/lib/errors.ts). */
export const tooLargeText = (max: number) =>
  `Files must be ${max / mb} MB or smaller.`;
