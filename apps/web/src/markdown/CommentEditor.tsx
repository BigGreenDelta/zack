import { FileHandler } from "@tiptap/extension-file-handler";
import { Placeholder } from "@tiptap/extensions";
import { EditorContent, useEditor } from "@tiptap/react";
import { useState } from "react";
import { useLanguage, useT } from "../i18n";
import { errorText } from "../lib/api";
import { DictateButton, insertDictation } from "../tasks/Dictate";
import { Orb } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import { IconArrowUp, IconPlus } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { blockBoundary } from "../wiki/editor/blocks";
import {
  LinkBar,
  LinkEditor,
  SelectionToolbar,
  TableBar,
} from "../wiki/editor/Chrome";
import { documentExtensions } from "../wiki/editor/extensions";
import { allowedHref } from "../wiki/editor/nodes";
import { insertFiles, pickFiles } from "../wiki/editor/uploads";
import { viewExtensions } from "../wiki/editor/views";
import type { CommentProps } from "./CommentBox";
import {
  CommentTable,
  commentAutoLink,
  commentBody,
  pastedComment,
  shouldSend,
} from "./comment";
import "./text.css";

export default function CommentEditor({ id, placeholder, send }: CommentProps) {
  const t = useT();
  const language = useLanguage();
  const [link, setLink] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [uploads, setUploads] = useState(0);
  const [empty, setEmpty] = useState(true);
  const busy = (delta: number) => setUploads((n) => n + delta);
  const openLink = () => setLink(true);
  const editor = useEditor({
    immediatelyRender: false,
    shouldRerenderOnTransaction: false,
    extensions: [
      ...documentExtensions(viewExtensions, language).map((extension) =>
        extension.name === "link"
          ? extension.configure({ shouldAutoLink: commentAutoLink })
          : extension,
      ),
      CommentTable,
      Placeholder.configure({ placeholder, showOnlyWhenEditable: true }),
      FileHandler.configure({
        onPaste: (e, files) => void insertFiles(e, files, undefined, busy),
        onDrop: (e, files, pos) =>
          void insertFiles(
            e,
            files,
            blockBoundary(e.state.doc, pos),
            busy,
            true,
          ),
      }),
    ],
    editorProps: {
      attributes: {
        ...(id ? { id } : {}),
        class:
          "wiki-prose stored-text max-h-40 min-h-6 overflow-y-auto py-[7px]",
        "data-compact": "true",
        role: "textbox",
        "aria-label": t("webTasks.commentLabel"),
        "aria-multiline": "true",
        "aria-invalid": String(!!error),
      },
      handlePaste: (view, event): boolean => {
        const data = event.clipboardData;
        if (
          !data ||
          data.files.length ||
          view.state.selection.$from.parent.type.spec.code
        )
          return false;
        const content = pastedComment(
          data.getData("text/plain"),
          data.getData("text/html"),
        );
        return !!content && !!editor?.commands.insertContent(content);
      },
      handleKeyDown: (_, event): boolean => {
        if (!editor || event.isComposing) return false;
        if (
          (event.ctrlKey || event.metaKey) &&
          event.key.toLowerCase() === "k"
        ) {
          openLink();
          return true;
        }
        // A fresh paragraph lets the page's block shortcuts match at the
        // start of the new line. Lists and cells keep their own keymaps.
        if (
          event.key === "Enter" &&
          event.shiftKey &&
          !event.ctrlKey &&
          !event.metaKey &&
          editor.state.selection.$from.depth === 1 &&
          editor.isActive("paragraph")
        )
          return editor.commands.splitBlock();
        if (shouldSend(event, editor)) {
          void submit();
          return true;
        }
        return false;
      },
    },
    onUpdate: ({ editor: e }) => {
      setEmpty(e.isEmpty);
      setError(null);
    },
  });

  async function submit() {
    if (!editor || uploads || editor.isEmpty) return;
    const draft = editor.getJSON();
    const body = commentBody(draft);
    if (!body) return;
    editor.commands.clearContent();
    try {
      await send(body);
    } catch (failure) {
      if (editor.isDestroyed) return;
      // A slow failure must not overwrite a second, half-written reply.
      if (editor.isEmpty) editor.commands.setContent(draft);
      else
        editor.commands.insertContentAt(0, draft.content ?? [], {
          updateSelection: false,
        });
      setError(errorText(failure, language));
    }
  }

  if (!editor)
    return <div className="well h-12 rounded-[24px]" aria-busy="true" />;
  return (
    <>
      <div className="well flex items-end gap-1.5 rounded-[24px] p-[5px] transition-shadow duration-150 focus-within:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_4px_rgb(from_var(--color-strom)_r_g_b/0.22)]">
        <Menu
          label={t("webWiki.blockEinfuegen")}
          align="start"
          trigger={
            <button
              type="button"
              className="press grid size-9 shrink-0 place-items-center rounded-full text-text-2 hover-fine:bg-fill-2 pointer-coarse:size-11"
            >
              <IconPlus size={16} />
            </button>
          }
          items={[
            {
              label: t("webWiki.bildOderDatei"),
              onSelect: () => pickFiles(editor, busy),
            },
            {
              label: t("webWiki.tabelle"),
              onSelect: () =>
                editor
                  .chain()
                  .focus()
                  .insertTable({ rows: 2, cols: 2, withHeaderRow: true })
                  .run(),
            },
            {
              label: t("webWiki.codeBlock"),
              onSelect: () => editor.chain().focus().toggleCodeBlock().run(),
            },
            { label: t("webWiki.seiteVerlinken"), onSelect: openLink },
            {
              label: t("webWiki.liste"),
              onSelect: () => editor.chain().focus().toggleBulletList().run(),
            },
            {
              label: t("webWiki.checkliste"),
              onSelect: () => editor.chain().focus().toggleTaskList().run(),
            },
          ]}
        />
        <EditorContent
          editor={editor}
          className="comment-content min-w-0 flex-1 self-center text-body"
        />
        <SelectionToolbar editor={editor} hidden={link} onLink={openLink} />
        <LinkEditor
          editor={editor}
          open={link}
          onClose={() => {
            editor.view.focus();
            setLink(false);
          }}
        />
        <LinkBar
          editor={editor}
          hidden={link}
          onEdit={openLink}
          onOpen={(href) => {
            if (allowedHref(href))
              window.open(href, "_blank", "noopener,noreferrer");
          }}
        />
        <TableBar editor={editor} />
        <DictateButton
          onText={(text) => {
            if (editor.isDestroyed) return;
            const { $from, $to } = editor.state.selection;
            const left = $from.nodeBefore?.text?.slice(-1) ?? "";
            const right = $to.nodeAfter?.text?.slice(0, 1) ?? "";
            const { value } = insertDictation(left + right, text, left.length);
            editor
              .chain()
              .focus()
              .insertContent({
                type: "text",
                text: value.slice(left.length, value.length - right.length),
              })
              .run();
          }}
        />
        {(!empty || uploads > 0) && (
          <Orb
            type="button"
            size="sm"
            disabled={!!uploads}
            onClick={() => void submit()}
            data-sound="press"
            aria-label={t("webTasks.send")}
            title={t("webTasks.sendHint")}
            className="max-sm:size-11 pointer-coarse:size-11"
          >
            <IconArrowUp size={16} />
          </Orb>
        )}
      </div>
      <FieldMessage>{error}</FieldMessage>
    </>
  );
}
