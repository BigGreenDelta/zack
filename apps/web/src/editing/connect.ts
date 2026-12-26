import type { Editor } from "@tiptap/core";
import type { Transaction } from "@tiptap/pm/state";
import { parseMarkdown } from "../wiki/editor/extensions";
import { atCursor, locate, remote, type Saved } from "./blocks";
import { type Anchor, type Peer, typingMs } from "./presence";

export type Location = { id: string; pos: number | null; typing: boolean };
export type Text = { bodyMd: string; updatedAt: string };

export function connect(
  editor: Editor,
  kind: "doc" | "task",
  id: string,
  base: () => Text,
  show: (people: Location[]) => void,
) {
  const tab = crypto.randomUUID();
  const url = `/api/v1/editing?${new URLSearchParams({ kind, id, tab })}`;
  const source = new EventSource(url);
  let saved: Saved;
  let peers: Peer[] = [];
  let index: number | null = null;
  let anchor: Anchor | null = null;
  let until = 0;
  let sequence = 0;
  let last = 0;
  let trailing: ReturnType<typeof setTimeout>;
  let expiry: ReturnType<typeof setTimeout>;
  let stale: ReturnType<typeof setTimeout>;

  function send() {
    clearTimeout(trailing);
    if (source.readyState !== EventSource.OPEN) return;
    last = Date.now();
    const cursor =
      index === null
        ? null
        : {
            anchor,
            typing: Math.max(0, until - last),
          };
    void fetch(url, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ sequence: ++sequence, cursor }),
      keepalive: !cursor,
    }).catch(() => {});
  }

  function render() {
    clearTimeout(expiry);
    const now = Date.now();
    const locations = peers.map((peer) => ({
      id: peer.id,
      pos: locate(editor.state.doc, saved, peer.anchor),
      typing: peer.typing > now,
    }));
    show(locations);
    // The last packet might have been a typing packet. Release locally too.
    const next = Math.min(...peers.map((p) => p.typing).filter((t) => t > now));
    if (Number.isFinite(next)) expiry = setTimeout(render, next - now);
  }

  function sync(typed = false) {
    const { doc, selection } = editor.state;
    const text = base();
    const changed = saved?.version !== text.updatedAt;
    if (changed)
      saved = {
        version: text.updatedAt,
        doc: editor.schema.nodeFromJSON(parseMarkdown(text.bodyMd)),
      };
    const here =
      document.hasFocus() && !document.hidden && editor.view.hasFocus()
        ? selection.$head.index(0)
        : null;
    const moved = here !== index;
    const wasTyping = until > Date.now();
    if (moved) until = 0;
    index = here;
    if (typed && here !== null) until = Date.now() + typingMs;
    const next = here === null ? null : atCursor(doc, saved, here);
    const update =
      moved ||
      next?.version !== anchor?.version ||
      next?.index !== anchor?.index;
    anchor = next;
    if (update || (typed && !wasTyping)) send();
    else if (typed && here !== null) {
      clearTimeout(trailing);
      trailing = setTimeout(send, Math.max(0, last + 800 - Date.now()));
    }
    if (changed || peers.length) render();
  }

  const leave = () => {
    if (index === null) return;
    index = anchor = null;
    until = 0;
    send();
  };
  const focus = () => sync();
  const transaction = ({ transaction: tr }: { transaction: Transaction }) => {
    if (tr.docChanged || tr.selectionSet) sync(tr.docChanged && !remote(tr));
  };
  const clear = () => {
    peers = [];
    render();
  };
  source.onopen = () => {
    if (index !== null) send();
  };
  source.onmessage = (event) => {
    clearTimeout(stale);
    stale = setTimeout(clear, 30_000);
    peers = (JSON.parse(event.data) as Peer[]).map((peer) => ({
      ...peer,
      typing: Date.now() + peer.typing,
    }));
    render();
  };
  source.onerror = clear;
  const heartbeat = setInterval(() => {
    if (index !== null) send();
  }, 10_000);
  editor.on("focus", focus).on("blur", leave).on("transaction", transaction);
  window.addEventListener("blur", leave);
  window.addEventListener("pagehide", leave);
  window.addEventListener("focus", focus);
  document.addEventListener("visibilitychange", focus);
  sync();
  return {
    // A save changes the version even when no editor transaction runs.
    saved() {
      if (saved.version !== base().updatedAt) sync();
    },
    close() {
      editor
        .off("focus", focus)
        .off("blur", leave)
        .off("transaction", transaction);
      window.removeEventListener("blur", leave);
      window.removeEventListener("pagehide", leave);
      window.removeEventListener("focus", focus);
      document.removeEventListener("visibilitychange", focus);
      leave();
      source.close();
      clearInterval(heartbeat);
      clearTimeout(stale);
      clearTimeout(expiry);
      clearTimeout(trailing);
    },
  };
}
