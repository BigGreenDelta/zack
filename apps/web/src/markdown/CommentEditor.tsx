import { FileHandler } from "@tiptap/extension-file-handler";
import { Placeholder } from "@tiptap/extensions";
import { Selection } from "@tiptap/pm/state";
import { EditorContent, useEditor } from "@tiptap/react";
import type { ErrorDetails } from "@zack/core";
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { LocalCopy } from "../drafts/localWords";
import {
  confirmed,
  isStamp,
  newestOwn,
  replyWords,
  type Send,
  type Stamp,
  unsent,
} from "../drafts/pendingComments";
import { LocalWords, Restored } from "../drafts/UnsavedText";
import { useLanguage, useT } from "../i18n";
import { useScope } from "../keyboard/registry";
import { ApiError, errorText, op } from "../lib/api";
import { useMe } from "../shell/data";
import { DictateButton, dictateInto } from "../tasks/Dictate";
import { Button, Orb } from "../ui/Button";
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
import { allowedHref } from "../wiki/editor/nodes";
import { insertFiles, pickFiles } from "../wiki/editor/uploads";
import { viewExtensions } from "../wiki/editor/views";
import { CommentLoading, type CommentProps, focusIfIdle } from "./CommentBox";
import {
  CommentTable,
  commentBody,
  commentEditDocument,
  commentExtensions,
  pastedComment,
  shouldSend,
} from "./comment";
import "./text.css";

export default function CommentEditor({
  replyTo,
  comments,
  fields,
  id,
  placeholder,
  send,
  edit,
}: CommentProps) {
  const t = useT();
  const language = useLanguage();
  const [link, setLink] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [uploads, setUploads] = useState(0);
  const [empty, setEmpty] = useState(!edit);
  const [saving, setSaving] = useState(false);
  const store = useContext(LocalWords);
  const copy = useRef<LocalCopy | undefined>(undefined);
  const { handle } = useMe();
  const receipt = useRef<Stamp | undefined>(undefined);
  const sending = useRef(new Set<Send & { request: Promise<unknown> }>());
  const [restored, setRestored] = useState(false);
  useScope("modal", saving);
  const [initial] = useState(() =>
    edit ? commentEditDocument(edit.body) : undefined,
  );
  const [conflict, setConflict] = useState<ErrorDetails["commentConflict"]>();
  const busy = (delta: number) => setUploads((n) => n + delta);
  const openLink = () => setLink(true);
  const editor = useEditor({
    immediatelyRender: false,
    content: initial,
    shouldRerenderOnTransaction: false,
    extensions: [
      ...commentExtensions(viewExtensions, language),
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
          view.state.schema,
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
        if (edit && event.key === "Escape" && !link) {
          event.stopPropagation();
          cancel();
          return true;
        }
        if (
          (!edit || event.ctrlKey || event.metaKey) &&
          shouldSend(event, editor)
        ) {
          void submit();
          return true;
        }
        return false;
      },
    },
    onUpdate: ({ editor: e }) => {
      setEmpty(e.isEmpty);
      setError(null);
      setRestored(false);
      if (e.isEmpty) copy.current?.flush();
      else copy.current?.schedule();
    },
  });

  useEffect(() => {
    if (!editor || !replyTo || !store || edit) return;
    const sends = sending.current;
    const local = store(replyTo, () =>
      replyWords(sends, editor.isEmpty ? "" : commentBody(editor.getJSON())),
    );
    copy.current = local;
    local.restore(
      ({ mine }) => {
        editor.commands.setContent(commentEditDocument(mine));
        setRestored(true);
      },
      async (mine, pending) => {
        const [kind, id] = replyTo.split(":");
        const comments =
          kind === "task-comment"
            ? await op("comment.list", {
                id: Number(id),
                author: handle,
                limit: 500,
              })
            : (await op("idea.get", { id })).comments;
        return unsent(mine, pending, handle, comments);
      },
    );
    return () =>
      local.close(
        sends.size
          ? Promise.allSettled(Array.from(sends, (item) => item.request))
          : undefined,
      );
  }, [editor, replyTo, store, edit, handle]);

  function unchanged() {
    return initial && editor?.state.doc.eq(editor.schema.nodeFromJSON(initial));
  }

  function dirty() {
    if (!editor || editor.isDestroyed) return false;
    return edit
      ? !!edit.drafts.length || !unchanged()
      : !editor.isEmpty && !copy.current?.flush();
  }

  useEffect(() => fields?.comment(edit ? "edit" : "reply", dirty));
  // Set the caret now. Tiptap's delayed autofocus could steal it back.
  useLayoutEffect(() => {
    if (!initial || !editor) return;
    const { state, view } = editor;
    view.dispatch(state.tr.setSelection(Selection.atEnd(state.doc)));
    focusIfIdle(view);
    if (view.hasFocus()) editor.commands.scrollIntoView();
  }, [editor, initial]);

  function cancel() {
    if (saving) return;
    if (!dirty() || window.confirm(t("webTasks.discardComment")))
      edit?.cancel();
    else editor?.view.focus();
  }

  async function submit() {
    if (!editor || uploads || saving || editor.isEmpty) return;
    if (edit && unchanged()) return cancel();
    const draft = editor.getJSON();
    const body = commentBody(draft);
    if (!body) return;
    if (edit) {
      setError(null);
      setSaving(true);
      editor.setEditable(false, false);
      try {
        await send(body);
      } catch (failure) {
        if (editor.isDestroyed) return;
        const changed =
          failure instanceof ApiError && failure.details?.commentConflict;
        if (changed) setConflict(changed);
        else setError(errorText(failure, language));
        // A synthetic update would immediately clear the failure message.
        editor.setEditable(true, false);
        focusIfIdle(editor.view);
        setSaving(false);
      }
      return;
    }
    // Clearing removes Send. Move focus first so the panel does not try
    // to restore it to a different control after a quick failure.
    focusIfIdle(editor.view);
    const item = {
      body,
      after: newestOwn(
        comments,
        handle,
        receipt.current,
        replyTo?.startsWith("task-comment:") ? 100 : undefined,
      ),
      request: Promise.resolve().then(() => send(body)),
    };
    sending.current.add(item);
    editor.commands.clearContent();
    try {
      const sent = await item.request;
      sending.current.delete(item);
      if (isStamp(sent)) {
        if (
          !receipt.current ||
          Date.parse(sent.createdAt) > Date.parse(receipt.current.createdAt)
        )
          receipt.current = sent;
        confirmed(sending.current, body, sent.id);
      }
      copy.current?.flush();
    } catch (failure) {
      copy.current?.failed(failure, body);
      if (editor.isDestroyed) return;
      sending.current.delete(item);
      // A slow failure must not overwrite a second, half-written reply.
      if (editor.isEmpty) editor.commands.setContent(draft);
      else
        editor.commands.insertContentAt(0, draft.content ?? [], {
          updateSelection: false,
        });
      setError(errorText(failure, language));
      focusIfIdle(editor.view);
    }
  }

  if (!editor) return <CommentLoading edit={edit} placeholder={placeholder} />;
  return (
    <>
      {restored && <Restored discard={() => editor.commands.clearContent()} />}
      <div className="well relative z-10 flex items-end gap-1.5 rounded-[24px] p-[5px] transition-shadow duration-150 focus-within:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_4px_rgb(from_var(--color-strom)_r_g_b/0.22)]">
        <Menu
          label={t("webWiki.blockEinfuegen")}
          onOpenChange={(open, { reason }) => {
            if (
              !open &&
              (reason === "escape-key" || reason === "trigger-press")
            )
              editor.view.focus();
          }}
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
              onSelect: () => {
                // Restore focus after the menu closes even if no file is chosen.
                editor.commands.focus();
                pickFiles(editor, busy);
              },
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
          data-comment-draft={edit || !empty ? "" : undefined}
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
        <DictateButton onText={(text) => dictateInto(editor, text)} />
        {!edit && (!empty || uploads > 0) && (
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
      {edit && (
        <div className="mt-2 flex justify-end gap-3">
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="max-sm:h-11 pointer-coarse:h-11"
            disabled={saving}
            onClick={cancel}
          >
            {t("webTasks.cancel")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="primary"
            className="max-sm:h-11 pointer-coarse:h-11"
            disabled={empty || saving || !!uploads}
            onClick={() => void submit()}
          >
            {t("webTasks.save")}
          </Button>
        </div>
      )}
      {edit && conflict && (
        <div role="alert" className="mt-2 text-meta">
          {t("webTasks.commentConflict")}
          <div className="mt-1 whitespace-pre-wrap wrap-anywhere">
            {conflict.current}
          </div>
          <Button
            type="button"
            size="sm"
            disabled={saving || !!uploads}
            onClick={() =>
              edit.resume(
                conflict.current,
                conflict.editedAt,
                commentBody(editor.getJSON()) || conflict.draft,
              )
            }
          >
            {t("webTasks.editSavedComment")}
          </Button>
        </div>
      )}
      {edit?.drafts.map((draft) => (
        <div key={draft} className="mt-2 text-meta">
          {t("webTasks.previousCommentDraft")}
          <div className="mt-1 whitespace-pre-wrap wrap-anywhere select-text">
            {draft}
          </div>
        </div>
      ))}
      <FieldMessage>{error}</FieldMessage>
    </>
  );
}
