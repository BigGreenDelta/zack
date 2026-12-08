import type { Editor } from "@tiptap/core";
import { uploadFile } from "../../lib/upload";
import { toast } from "../../ui/Toast";

/** Images the browser shows from an `octet-stream` download (no SVG). */
const showable = /^image\/(png|jpe?g|gif|webp|avif)$/;

/**
 * Uploads files and inserts them at `pos`: images as images, everything else
 * as a link to the download. Reports how many uploads are running.
 */
export async function insertFiles(
  editor: Editor,
  files: File[],
  pos: number | undefined,
  onBusy: (delta: number) => void,
) {
  for (const file of files) {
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
    } catch (error) {
      toast.error(
        error instanceof Error ? error.message : "Hochladen fehlgeschlagen.",
      );
    } finally {
      onBusy(-1);
    }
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
