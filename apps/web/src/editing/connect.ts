import type { Editor, EditorEvents } from "@tiptap/core";
import { Plugin, PluginKey, TextSelection } from "@tiptap/pm/state";
import { AddMarkStep, ReplaceStep } from "@tiptap/pm/transform";
import { storedDocument } from "../markdown/document";
import { parseMarkdown } from "../wiki/editor/extensions";
import {
  atCursor,
  blocks,
  locate,
  mapBlock,
  preserves,
  remote,
  type Saved,
} from "./blocks";
import { type Anchor, type EditingKind, type Peer, typingMs } from "./presence";

export type Location = {
  id: string;
  pos: number | null;
  typing: boolean;
  locked: boolean;
  live: boolean;
};
export type Text = { bodyMd: string; updatedAt: string };
type Position = { pos: number; index: number; expires: number };

export function connect(
  editor: Editor,
  kind: EditingKind,
  id: string,
  base: () => Text,
  show: (people: Location[]) => void,
  refused: () => void,
  onDraft?: () => void,
) {
  const tab = crypto.randomUUID();
  const url = `/api/v1/editing?${new URLSearchParams({ kind, id, tab })}`;
  let source: EventSource | undefined;
  let closed = false;
  let saved: Saved;
  let peers: Peer[] = [];
  let displayed = new Map<string, Location>();
  let positions = new Map<string, Position>();
  let index: number | null = null;
  let anchor: Anchor | null = null;
  let cursorDoc = editor.state.doc;
  let until = 0;
  let grace = 0;
  let sequence = 0;
  let last = 0;
  let trailing: ReturnType<typeof setTimeout>;
  let expiry: ReturnType<typeof setTimeout>;
  let stale: ReturnType<typeof setTimeout>;

  function send() {
    clearTimeout(trailing);
    if (source?.readyState !== EventSource.OPEN) return;
    last = Date.now();
    const cursor =
      index === null
        ? null
        : {
            anchor: editor.state.doc === cursorDoc ? anchor : null,
            typing: Math.max(0, until - last),
          };
    void fetch("/api/v1/editing", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ kind, id, tab, sequence: ++sequence, cursor }),
      keepalive: !cursor,
    }).catch(() => {});
  }

  // Either the cursor packet or the saved text can arrive first. Only a
  // confirmed match can start a new two-second window.
  function locatePeers(now: number) {
    const doc = editor.state.doc;
    const next = new Map<string, Position>();
    for (const { id, anchor } of peers) {
      if (!anchor) continue;
      const pos = locate(doc, saved, anchor);
      if (pos !== null) {
        next.set(id, { pos, index: anchor.index, expires: Infinity });
        continue;
      }
      const prev = positions.get(id);
      if (
        !prev ||
        prev.index !== anchor.index ||
        prev.expires <= now ||
        blocks(doc, kind)[prev.index]?.pos !== prev.pos
      )
        continue;
      if (anchor.version === saved.version && prev.expires === Infinity)
        continue;
      prev.expires = Math.min(prev.expires, now + 2000);
      next.set(id, prev);
    }
    positions = next;
  }

  function locations(now: number, doc = editor.state.doc) {
    return peers.map((peer) => {
      const last = positions.get(peer.id);
      const pos =
        last &&
        last.expires > now &&
        blocks(doc, kind)[last.index]?.pos === last.pos
          ? last.pos
          : null;
      const typing = peer.typing > now;
      const previous = displayed.get(peer.id);
      const mine =
        anchor !== null &&
        peer.anchor?.index === anchor.index &&
        Math.max(grace, until) > now;
      return {
        id: peer.id,
        pos,
        typing,
        // After the first pause, keep the label current outside the live
        // region until this person leaves and comes back.
        live: !previous || (previous.live && (!previous.typing || typing)),
        locked: pos !== null && typing && !mine,
      };
    });
  }

  function render() {
    clearTimeout(expiry);
    const now = Date.now();
    locatePeers(now);
    const people = locations(now);
    displayed = new Map(people.map((person) => [person.id, person]));
    show(people);
    // The last packet might have been a typing packet. Release locally too.
    const next = Math.min(
      ...[grace, until, ...peers.map((p) => p.typing)].filter((t) => t > now),
      ...Array.from(positions.values(), (p) => p.expires),
    );
    if (Number.isFinite(next)) expiry = setTimeout(render, next - now);
  }

  function sync(typed = false) {
    const { doc, selection } = editor.state;
    const text = base();
    const changed = saved?.version !== text.updatedAt;
    if (changed)
      saved = {
        kind,
        version: text.updatedAt,
        doc: editor.schema.nodeFromJSON(
          (kind !== "doc" ? storedDocument : parseMarkdown)(text.bodyMd),
        ),
      };
    const here =
      document.hasFocus() && !document.hidden && editor.view.hasFocus()
        ? selection.$head.index(0)
        : null;
    const next = here === null ? null : atCursor(doc, saved, here);
    const moved = next && anchor ? next.index !== anchor.index : here !== index;
    const wasTyping = until > Date.now();
    if (moved) grace = until = 0;
    index = here;
    if (typed && here !== null) until = Date.now() + typingMs;
    const update =
      moved ||
      next?.version !== anchor?.version ||
      next?.index !== anchor?.index;
    anchor = next;
    cursorDoc = doc;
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
  const transaction = ({
    transaction: tr,
    appendedTransactions,
  }: EditorEvents["transaction"]) => {
    for (const change of [tr, ...appendedTransactions]) {
      if (!change.docChanged) continue;
      for (const [id, previous] of positions) {
        const pos = mapBlock(change, previous.pos, kind);
        if (
          pos === null ||
          blocks(change.doc, kind)[previous.index]?.pos !== pos
        ) {
          positions.delete(id);
          continue;
        }
        // applyMarkdown dispatches before advancing the saved version.
        if (remote(change))
          previous.expires = Math.min(previous.expires, Date.now() + 2000);
        previous.pos = pos;
      }
    }
    if (!tr.docChanged && !tr.selectionSet) return;
    if (!remote(tr)) return sync(tr.docChanged);
    // Map locks immediately, but publish our cursor only once reconcile
    // has advanced the baseline to match the incoming text.
    if (peers.length) render();
    queueMicrotask(() => {
      if (!closed) sync();
    });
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
    const besideMe = (p: Peer) =>
      p.typing > now && anchor !== null && p.anchor?.index === anchor.index;
    if (incoming.some(besideMe) && !peers.some(besideMe)) grace = now + 1000;
    peers = incoming;
    render();
  }
  let retry: ReturnType<typeof setTimeout>;
  let delay = 1000;
  // EventSource hides the HTTP status. Once it gives up, check access
  // without joining a room or repeatedly reopening a forbidden stream.
  function reconnect(closed: EventSource) {
    retry = setTimeout(
      async () => {
        const response = await fetch("/api/v1/editing", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ kind, id, tab, probe: true }),
          signal: AbortSignal.timeout(10_000),
        }).catch(() => null);
        if (source !== closed) return;
        if (response && [401, 403, 404].includes(response.status)) return;
        if (!response?.ok) return reconnect(closed);
        source = undefined;
        listen();
      },
      // Spread tabs sharing one rate limit across the whole backoff window.
      delay * (1 + Math.random()),
    );
    delay = Math.min(delay * 2, 15_000);
  }
  function disconnect() {
    clearTimeout(retry);
    source?.close();
    source = undefined;
    clearTimeout(stale);
  }
  function offline() {
    disconnect();
    clear();
  }
  function listen() {
    if (document.hidden || source) return;
    const stream = new EventSource(url);
    source = stream;
    if (onDraft) stream.addEventListener("draft", onDraft);
    stream.onopen = () => {
      onDraft?.();
      delay = 1000;
      if (index !== null) send();
    };
    stream.onmessage = receive;
    stream.onerror = () => {
      if (stream !== source) return;
      clear();
      if (stream.readyState === EventSource.CLOSED) reconnect(stream);
    };
  }
  function visibility() {
    if (document.hidden) {
      leave();
      offline();
    } else {
      listen();
      sync();
    }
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
  document.addEventListener("visibilitychange", visibility);
  sync();
  const key = new PluginKey("editingPeers");
  editor.registerPlugin(
    new Plugin({
      key,
      // Replacing the locked paragraph while dropping an empty line can
      // map the cursor into its neighbour. Keep blocked keys in the lock.
      appendTransaction(transactions, before, after) {
        const { selection } = before;
        if (
          !(selection instanceof TextSelection) ||
          selection.$cursor?.depth !== 1 ||
          !transactions.some(remote) ||
          transactions.some((tr) => tr.selectionSet)
        )
          return;
        const cursor = selection.$cursor;
        const start = cursor.before(1);
        if (
          !locations(Date.now(), before.doc).some(
            (p) => p.locked && p.pos === start,
          )
        )
          return;
        const old = blocks(before.doc, kind);
        const index = old.findIndex((block) => block.pos === start);
        const live = blocks(after.doc, kind);
        const target = live[index];
        if (
          !target ||
          target.editorIndex === after.selection.$head.index(0) ||
          !target.node.sameMarkup(cursor.parent) ||
          old.length !== live.length ||
          old.some(({ node }, i) => i !== index && !node.eq(live[i].node))
        )
          return;
        const offset = Math.min(cursor.parentOffset, target.node.content.size);
        return after.tr.setSelection(
          TextSelection.create(after.doc, target.pos + 1 + offset),
        );
      },
      props: {
        handleDOMEvents: {
          // TaskItem toggles its own checkbox before dispatching the edit.
          // Cancel activation so the browser restores the original value.
          click(view, event) {
            const input = event.target as HTMLInputElement | null;
            if (input?.tagName !== "INPUT" || input.type !== "checkbox")
              return false;
            for (const { locked, pos } of locations(Date.now())) {
              if (
                locked &&
                pos !== null &&
                view.nodeDOM(pos)?.contains(input)
              ) {
                event.preventDefault();
                refused();
                return true;
              }
            }
            return false;
          },
        },
      },
      filterTransaction(tr) {
        if (!tr.docChanged || remote(tr)) return true;
        // Appended transactions can already see a shorter document while
        // the editor is still dispatching the replacement to listeners.
        const allowed = locations(Date.now(), tr.before).every(
          ({ locked, pos }) =>
            !locked || pos === null || preserves(tr, pos, kind),
        );
        if (allowed) return true;
        // An upload or subpage may finish after the lock arrived. Explain
        // why its link is missing, but keep ordinary keystrokes quiet.
        const inserted = tr.steps.some((step, i) => {
          if (step instanceof AddMarkStep)
            return step.mark.type.name === "link";
          if (!(step instanceof ReplaceStep)) return false;
          const inherited = tr.docs[i].resolve(step.from).marks();
          let found = false;
          step.slice.content.descendants((node) => {
            if (
              node.type.name === "image" ||
              node.marks.some(
                (m) => m.type.name === "link" && !m.isInSet(inherited),
              )
            )
              found = true;
            return !found;
          });
          return found;
        });
        if (inserted) refused();
        return false;
      },
    }),
  );
  return {
    // A save changes the version even when no editor transaction runs.
    saved() {
      if (saved.version !== base().updatedAt) sync();
    },
    close() {
      closed = true;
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
      document.removeEventListener("visibilitychange", visibility);
      leave();
      disconnect();
      clearInterval(heartbeat);
      clearTimeout(expiry);
      clearTimeout(trailing);
    },
  };
}
