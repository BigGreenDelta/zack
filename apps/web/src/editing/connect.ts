import type { Editor } from "@tiptap/core";
import { Plugin, PluginKey, type Transaction } from "@tiptap/pm/state";
import { parseMarkdown } from "../wiki/editor/extensions";
import { atCursor, locate, preserves, remote, type Saved } from "./blocks";
import { type Anchor, type Peer, typingMs } from "./presence";

export type Location = {
  id: string;
  pos: number | null;
  typing: boolean;
  locked: boolean;
};
export type Text = { bodyMd: string; updatedAt: string };

export function connect(
  editor: Editor,
  kind: "doc" | "task",
  id: string,
  base: () => Text,
  show: (people: Location[]) => void,
  onDraft?: () => void,
) {
  const tab = crypto.randomUUID();
  const url = `/api/v1/editing?${new URLSearchParams({ kind, id, tab })}`;
  let source = new EventSource(url);
  let saved: Saved;
  let peers: Peer[] = [];
  let index: number | null = null;
  let anchor: Anchor | null = null;
  let until = 0;
  let grace = 0;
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
    void fetch("/api/v1/editing", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ kind, id, tab, sequence: ++sequence, cursor }),
      keepalive: !cursor,
    }).catch(() => {});
  }

  function locations(doc: Saved["doc"], now: number) {
    return peers.map((peer) => {
      const pos = locate(doc, saved, peer.anchor);
      const typing = peer.typing > now;
      const mine = peer.anchor?.index === index && Math.max(grace, until) > now;
      return {
        id: peer.id,
        pos,
        typing,
        locked: pos !== null && typing && !mine,
      };
    });
  }

  function render() {
    clearTimeout(expiry);
    const now = Date.now();
    show(locations(editor.state.doc, now));
    // The last packet might have been a typing packet. Release locally too.
    const next = Math.min(
      ...[grace, until, ...peers.map((p) => p.typing)].filter((t) => t > now),
    );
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
    if (moved) grace = until = 0;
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
    grace = until = 0;
    send();
    if (peers.length) render();
  };
  const focus = () => sync();
  const transaction = ({ transaction: tr }: { transaction: Transaction }) => {
    if (tr.docChanged || tr.selectionSet) sync(tr.docChanged && !remote(tr));
  };
  const clear = () => {
    peers = [];
    render();
  };
  function receive(event: MessageEvent) {
    clearTimeout(stale);
    stale = setTimeout(clear, 30_000);
    const now = Date.now();
    const incoming = (JSON.parse(event.data) as Peer[]).map((peer) => ({
      ...peer,
      typing: now + peer.typing,
    }));
    // Both cursors were already here when the first keystroke arrived.
    // Give the other typist a second to start, once per typing interval.
    const besideMe = (p: Peer) => p.typing > now && p.anchor?.index === index;
    if (incoming.some(besideMe) && !peers.some(besideMe)) grace = now + 1000;
    peers = incoming;
    render();
  }
  function offline() {
    source.close();
    clear();
  }
  function listen() {
    if (source.readyState === EventSource.CLOSED) source = new EventSource(url);
    if (onDraft) source.addEventListener("draft", onDraft);
    source.onopen = () => {
      onDraft?.();
      if (index !== null) send();
    };
    source.onmessage = receive;
    source.onerror = clear;
  }
  listen();
  window.addEventListener("offline", offline);
  window.addEventListener("online", listen);
  const heartbeat = setInterval(() => {
    if (index !== null) send();
  }, 10_000);
  editor.on("focus", focus).on("blur", leave).on("transaction", transaction);
  window.addEventListener("blur", leave);
  window.addEventListener("pagehide", leave);
  window.addEventListener("focus", focus);
  document.addEventListener("visibilitychange", focus);
  sync();
  const key = new PluginKey("editingPeers");
  editor.registerPlugin(
    new Plugin({
      key,
      filterTransaction(tr) {
        if (!tr.docChanged || remote(tr) || saved.version !== base().updatedAt)
          return true;
        return locations(tr.before, Date.now()).every(
          ({ locked, pos }) => !locked || pos === null || preserves(tr, pos),
        );
      },
    }),
  );
  return {
    // A save changes the version even when no editor transaction runs.
    saved() {
      if (saved.version !== base().updatedAt) sync();
    },
    close() {
      editor.unregisterPlugin(key);
      editor
        .off("focus", focus)
        .off("blur", leave)
        .off("transaction", transaction);
      window.removeEventListener("blur", leave);
      window.removeEventListener("pagehide", leave);
      window.removeEventListener("focus", focus);
      window.removeEventListener("offline", offline);
      window.removeEventListener("online", listen);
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
