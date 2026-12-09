export {
  bundleSlug,
  type EnvBlock,
  isEnvBlock,
  keyName,
  normalizeName,
  parseEnvBlock,
} from "@zack/core/env";

/** Larger files are not `.env` files. */
const maxEnvFileBytes = 256 * 1024;

/** A file that may hold keys: a `.env` (no type in the browser) or any small text file. */
export const mayHoldKeys = (file: File) =>
  (file.type === "" || file.type.startsWith("text/")) &&
  file.size <= maxEnvFileBytes;

/** The text of a dropped file that may hold keys; images and the like give nothing. */
export async function envFileText(file: File): Promise<string> {
  return mayHoldKeys(file) ? file.text() : "";
}
