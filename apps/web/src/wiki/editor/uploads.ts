import type { Editor } from "@tiptap/core";
import type { Transaction } from "@tiptap/pm/state";
import { errorText } from "../../lib/api";
import { uploadFile } from "../../lib/upload";
import { playSound } from "../../settings/sound";
import { toast } from "../../ui/Toast";

/** Images the browser shows from an `octet-stream` download (no SVG). */
const showable = /^image\/(png|jpe?g|gif|webp|avif)$/;

/**
 * Uploads files and inserts them at `pos` in the order given: images as
 * images, everything else as a link to the download. Reports how many
 * uploads are running; a drop sounds once all of its uploads are settled.
 */
export async function insertFiles(
  editor: Editor,
  files: File[],
  pos: number | undefined,
  onBusy: (delta: number) => void,
  dropped = false,
) {
  // Edits made while uploading move the spot; each file lands after the last.
  let at = pos;
  const follow = ({ transaction }: { transaction: Transaction }) => {
    if (at !== undefined) at = transaction.mapping.map(at, 1);
  };
  editor.on("transaction", follow);
  let failed = false;
  try {
    for (const file of files)
      if (!(await insertFile(editor, file, at, onBusy))) failed = true;
  } finally {
    editor.off("transaction", follow);
  }
  if (dropped) playSound(failed ? "error" : "drop");
}

async function insertFile(
  editor: Editor,
  file: File,
  pos: number | undefined,
  onBusy: (delta: number) => void,
) {
  onBusy(1);
  try {
    const uploaded = await uploadFile(file);
    const src = `/api/v1/files/${uploaded.id}`;
    const content = showable.test(file.type)
      ? { type: "image", attrs: { src, alt: file.name } }
      : {
          type: "paragraph",
          content: [
            {
              type: "text",
              text: file.name,
              marks: [{ type: "link", attrs: { href: src } }],
            },
          ],
        };
    const chain = editor.chain();
    if (pos === undefined) chain.focus().insertContent(content).run();
    else chain.insertContentAt(pos, content).run();
    return true;
  } catch (error) {
    toast.error(errorText(error));
    return false;
  } finally {
    onBusy(-1);
  }
}

/** Opens the file picker and inserts what was chosen at the cursor. */
export function pickFiles(editor: Editor, onBusy: (delta: number) => void) {
  const input = document.createElement("input");
  input.type = "file";
  input.multiple = true;
  input.onchange = () => {
    if (input.files?.length)
      void insertFiles(editor, Array.from(input.files), undefined, onBusy);
  };
  input.click();
}
