export {
  bundleSlug,
  type EnvBlock,
  isEnvBlock,
  keyName,
  normalizeName,
  parseEnvBlock,
} from "@zack/core/env";

import { readDropped } from "../shell/file-places";

/** Larger files are not `.env` files. */
const maxEnvFileBytes = 256 * 1024;

/** A file that may hold keys: a `.env` (no type in the browser) or any small text file. */
export const mayHoldKeys = (file: File) =>
  (file.type === "" || file.type.startsWith("text/")) &&
  file.size <= maxEnvFileBytes;

/** NUL and other controls (tab and line ends aside), or text that was not UTF-8. */
function binary(text: string) {
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    const control = code < 32 && code !== 9 && code !== 10 && code !== 13;
    if (control || code === 127 || code === 0xfffd) return true;
  }
  return false;
}

/**
 * The text of a dropped file that may hold keys: "" for images, binaries
 * and the like, null when the browser could not read the file.
 */
export async function envFileText(file: File): Promise<string | null> {
  if (!mayHoldKeys(file)) return "";
  const text = await readDropped(file);
  return text !== null && binary(text) ? "" : text;
}
