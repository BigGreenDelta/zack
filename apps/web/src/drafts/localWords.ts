import type { OpInput } from "@zack/core";
import { credential } from "@zack/core/credential";
import type { Sending } from "./pendingComments";
import { additions } from "./recovery";

export type CommentKey = `${"task" | "idea"}-comment:${number}`;
export type WordKey = CommentKey | `${OpInput<"draft.get">["kind"]}:${string}`;
type Words = { base: string; mine: string; sending?: Sending };
type Entry = Words & { at: number };
const prefix = "zack:words:";
const owner = `${prefix}owner`;
const lifetime = 14 * 24 * 60 * 60 * 1000;

// localStorage is already scoped to the workspace origin. A new sign-in
// invalidates even delayed writes from other tabs of the previous session.
function attempt<T>(run: () => T) {
  try {
    return run();
  } catch {
    // Storage disabled, full or unavailable in this browsing context.
  }
}

function keys(start: string) {
  return Object.keys(localStorage).filter((key) => key.startsWith(start));
}

export function clearWords() {
  attempt(() => {
    localStorage.removeItem(owner);
    for (const key of keys(prefix)) localStorage.removeItem(key);
  });
}

function read(key: string) {
  const raw = localStorage.getItem(key);
  if (!raw) return;
  const entry = attempt<Entry>(() => JSON.parse(raw));
  if (
    entry &&
    typeof entry.at === "number" &&
    Date.now() - entry.at < lifetime &&
    typeof entry.base === "string" &&
    typeof entry.mine === "string" &&
    !credential.test(entry.mine) &&
    !credential.test(entry.base)
  )
    return entry;
  localStorage.removeItem(key);
}

function lost(error: unknown) {
  return (
    !!error &&
    typeof error === "object" &&
    "code" in error &&
    ["forbidden", "not_found", "area_disabled"].includes(String(error.code))
  );
}

export function browserWords(
  person: string,
  check: (key: WordKey) => Promise<unknown>,
  copy: (text: string) => void,
) {
  return attempt(() => {
    let session = localStorage.getItem(owner);
    if (!session?.startsWith(`${person}:`)) {
      clearWords();
      session = `${person}:${crypto.randomUUID()}`;
      localStorage.setItem(owner, session);
    }
    const active = () => localStorage.getItem(owner) === session;
    const root = `${prefix}${session}:`;
    // A deleted record may never mount an editor again. Check only records
    // with outstanding words, without sending any of those words.
    for (const key of keys(root)) {
      const entry = read(key);
      if (!entry) continue;
      const target = key.slice(root.length, key.lastIndexOf(":")) as WordKey;
      void check(target).catch((error) => {
        if (!lost(error)) return;
        attempt(() => {
          if (!active() || read(key)?.at !== entry.at) return;
          localStorage.removeItem(key);
          copy(additions(entry.base, entry.mine));
        });
      });
    }

    if (!navigator.locks) return;
    const closing = new Set<string>();
    return (target: WordKey, current: () => Words | undefined) => {
      const start = `${root}${target}:`;
      const key = start + crypto.randomUUID();
      let closed = false;
      let denied = false;
      let refused: string | undefined;
      let reported = false;
      let restored = false;
      let retry: (() => void) | undefined;
      let taken: string | undefined;
      const clearTaken = () => {
        if (taken) localStorage.removeItem(taken);
        taken = undefined;
      };
      let timer: ReturnType<typeof setTimeout> | undefined;
      let deadline: ReturnType<typeof setTimeout> | undefined;
      let release: () => void;
      const done = new Promise<void>((resolve) => {
        release = resolve;
      });
      // The browser drops the lock even on a crash. Never reuse another
      // editor's key: its last request may still finish after unmount.
      void navigator.locks.request(key, () => done).catch(() => {});
      const flush = (snapshot?: Words) => {
        clearTimeout(timer);
        clearTimeout(deadline);
        deadline = undefined;
        timer = undefined;
        return attempt(() => {
          if (!active() || (closed && !taken && !localStorage.getItem(key)))
            return reported;
          const words = snapshot ?? current();
          if (
            !words ||
            denied ||
            words.mine === refused ||
            credential.test(words.base) ||
            credential.test(words.mine)
          ) {
            localStorage.removeItem(key);
            clearTaken();
            if (!words && retry && !closed && !denied) {
              queueMicrotask(retry);
              retry = undefined;
            }
            return reported;
          }
          localStorage.setItem(
            key,
            JSON.stringify({ ...words, at: Date.now() }),
          );
          clearTaken();
          return true;
        });
      };
      const onHide = () => flush();
      window.addEventListener("pagehide", onHide);
      document.addEventListener("visibilitychange", onHide);
      return {
        schedule(large = false) {
          // Reuse the next large autosave's Markdown. If saving stalls,
          // keep a copy after a pause or four seconds of steady typing.
          if (large) {
            clearTimeout(timer);
            timer = setTimeout(flush, 1000);
            deadline ??= setTimeout(flush, 4000);
          } else timer ??= setTimeout(flush, 200);
        },
        flush,
        restore(
          apply: (entry: Words, retrying?: boolean) => void,
          verify?: (mine: string, sending: Sending) => Promise<string>,
        ) {
          for (const other of attempt(() => keys(start)) ?? []) {
            if (other === key) continue;
            void navigator.locks
              .request(
                other,
                { ifAvailable: !closing.has(other) },
                async (lock) => {
                  if (!lock || closed || restored || denied || !active())
                    return;
                  const entry = read(other);
                  if (!entry) return;
                  if (entry.sending?.length && verify) {
                    const mine = await verify(entry.mine, entry.sending);
                    if (!active() || read(other)?.at !== entry.at) return;
                    if (!mine) return localStorage.removeItem(other);
                    if (closed || restored || denied) return;
                    entry.mine = mine;
                  }
                  if (current()) {
                    // A key can beat draft.get. Wait for acknowledgement
                    // before merging against the new server baseline.
                    if (!verify)
                      retry = () => this.restore((entry) => apply(entry, true));
                    return;
                  }
                  restored = true;
                  retry = undefined;
                  apply(entry);
                  // At quota there may only be room for the original. Hold
                  // its lock until we can replace it or the editor closes.
                  taken = other;
                  flush();
                  if (taken) return done;
                },
              )
              .catch(() => {});
          }
        },
        failed(error: unknown, submitted?: string) {
          if (denied) return;
          denied = lost(error);
          if (
            !denied &&
            !(
              error instanceof Error && /credential|secret/i.test(error.message)
            )
          )
            return;
          const words = current();
          if (!denied) refused = submitted ?? words?.mine;
          if (denied && words && attempt(active)) {
            reported = true;
            copy(additions(words.base, words.mine));
          }
          flush();
        },
        close(sends?: Promise<unknown>) {
          window.removeEventListener("pagehide", onHide);
          document.removeEventListener("visibilitychange", onHide);
          flush();
          closed = true;
          if (!sends) return release();
          // A reopened composer in this tab can wait for these requests.
          // Never wait for a different live tab to give up its own draft.
          const held = taken ?? key;
          closing.add(held);
          void sends.finally(() => {
            closing.delete(held);
            release();
          });
        },
      };
    };
  });
}

export type WordStore = ReturnType<typeof browserWords>;
export type LocalCopy = ReturnType<NonNullable<WordStore>>;
