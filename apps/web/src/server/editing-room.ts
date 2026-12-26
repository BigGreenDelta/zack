import { type Cursor, hereMs, type Peer, typingMs } from "../editing/presence";

type Tab = {
  id: string;
  notify: () => void;
  draft?: () => void;
  sequence: number;
  cursor?: Cursor;
  timer?: ReturnType<typeof setTimeout>;
};

/** One page or task on this server. Only a connected tab can announce a cursor. */
export class EditingRoom {
  private tabs = new Map<string, Tab>();

  get empty() {
    return !this.tabs.size;
  }

  draftChanged() {
    for (const tab of this.tabs.values()) tab.draft?.();
  }

  join(key: string, id: string, notify: () => void, draft?: () => void) {
    const tab = { id, notify, draft, sequence: 0 };
    const old = this.tabs.get(key);
    if (old) this.clear(old);
    this.tabs.set(key, tab);
    return () => {
      if (this.tabs.get(key) !== tab) return;
      this.tabs.delete(key);
      this.clear(tab);
    };
  }

  private changed(id: string) {
    for (const tab of this.tabs.values()) if (tab.id !== id) tab.notify();
  }

  private clear(tab: Tab) {
    clearTimeout(tab.timer);
    if (tab.cursor) {
      tab.cursor = undefined;
      this.changed(tab.id);
    }
  }

  leaveField(key: string) {
    const tab = this.tabs.get(key);
    if (tab) this.clear(tab);
  }

  update(key: string, sequence: number, cursor: Cursor | null) {
    const tab = this.tabs.get(key);
    // A slow request must not put back a cursor after a move or blur.
    if (!tab || sequence <= tab.sequence) return;
    tab.sequence = sequence;
    if (!cursor) return this.clear(tab);
    clearTimeout(tab.timer);
    const typing = Math.min(cursor.typing, typingMs);
    tab.cursor = { anchor: cursor.anchor, typing: Date.now() + typing };
    const expire = () => this.clear(tab);
    tab.timer = typing
      ? setTimeout(() => {
          tab.timer = setTimeout(expire, hereMs - typing);
          this.changed(tab.id);
        }, typing)
      : setTimeout(expire, hereMs);
    this.changed(tab.id);
  }

  /** One avatar per person. A second tab never sees its own person. */
  peers(viewer: string): Peer[] {
    const peers = new Map<string, Peer>();
    for (const { id, cursor } of this.tabs.values()) {
      if (!cursor || id === viewer) continue;
      const typing = Math.max(0, cursor.typing - Date.now());
      if (!peers.has(id) || typing > 0)
        peers.set(id, { id, anchor: cursor.anchor, typing });
    }
    return [...peers.values()];
  }
}
