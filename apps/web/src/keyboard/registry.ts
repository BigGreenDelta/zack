import {
  useEffect,
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
} from "react";
import { tinykeys } from "tinykeys";
import { type ShortcutDef, type ShortcutId, shortcuts } from "./shortcuts";

/**
 * Scopes decide which handlers may fire. The top of the stack is active:
 * `app` is the page, `panel` the open task panel; dialogs (palette, composer,
 * pickers, help) push `modal`, where only `"*"` handlers fire.
 */
export type Scope = "app" | "panel" | "modal";
type Handler = {
  scope: Scope[] | "*";
  run: (event: KeyboardEvent) => void;
};

const handlers = new Map<ShortcutId, Handler[]>();
let scopes: { id: number; scope: Scope }[] = [];
let scopeSequence = 0;
const scopeListeners = new Set<() => void>();

const activeScope = (): Scope => scopes.at(-1)?.scope ?? "app";

function typingIn(target: EventTarget | null) {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable ||
      target.matches("input, textarea, select, [role='combobox']"))
  );
}

/** Runs the active handler of a shortcut; false when none took the event. */
function dispatch(id: ShortcutId, event: KeyboardEvent) {
  const def: ShortcutDef = shortcuts[id];
  if (event.repeat && !def.repeat) return false;
  if (!def.inInputs && typingIn(event.target)) return false;
  const scope = activeScope();
  const handler = handlers
    .get(id)
    ?.findLast((entry) => entry.scope === "*" || entry.scope.includes(scope));
  if (!handler) return false;
  event.preventDefault();
  handler.run(event);
  return true;
}

/** Installs the single global key listener. Mount once, at the root. */
export function useKeyboardRoot() {
  useEffect(() => {
    const entries = Object.entries(shortcuts).flatMap(([id, def]) =>
      def.keys.map((keys) => [keys, id as ShortcutId] as const),
    );
    // Sequences first, so "g b" wins over "b" (tinykeys fires the first match).
    entries.sort((a, b) => b[0].split(" ").length - a[0].split(" ").length);
    // Several shortcuts may share a key (↑ moves in a list, passes on in the
    // inbox); the first one with an active handler takes the event.
    const byKeys = new Map<string, ShortcutId[]>();
    for (const [keys, id] of entries)
      byKeys.set(keys, [...(byKeys.get(keys) ?? []), id]);
    const map = Object.fromEntries(
      [...byKeys].map(([keys, ids]) => [
        keys,
        (event: KeyboardEvent) => ids.some((id) => dispatch(id, event)),
      ]),
    );
    return tinykeys(window, map, { ignore: (event) => event.isComposing });
  }, []);
}

/**
 * Binds a handler to a shortcut from the registry while the component is
 * mounted. The latest handler is always used; no need to memoize it.
 */
export function useShortcut(
  id: ShortcutId,
  run: (event: KeyboardEvent) => void,
  {
    scope = "app",
    enabled = true,
  }: { scope?: Scope | Scope[] | "*"; enabled?: boolean } = {},
) {
  const scopeKey = scope === "*" ? "*" : [scope].flat().sort().join(" ");
  const latest = useRef(run);
  useLayoutEffect(() => {
    latest.current = run;
  });
  useEffect(() => {
    if (!enabled) return;
    const handler: Handler = {
      scope: scopeKey === "*" ? "*" : (scopeKey.split(" ") as Scope[]),
      run: (event) => latest.current(event),
    };
    handlers.set(id, [...(handlers.get(id) ?? []), handler]);
    return () => {
      handlers.set(
        id,
        (handlers.get(id) ?? []).filter((entry) => entry !== handler),
      );
    };
  }, [id, scopeKey, enabled]);
}

/** Pushes a scope while `active` is true (e.g. while a dialog is open). */
export function useScope(scope: Scope, active: boolean) {
  useEffect(() => {
    if (!active) return;
    const entry = { id: ++scopeSequence, scope };
    scopes = [...scopes, entry];
    for (const listener of scopeListeners) listener();
    return () => {
      scopes = scopes.filter((item) => item.id !== entry.id);
      for (const listener of scopeListeners) listener();
    };
  }, [scope, active]);
}

/** The currently active scope, for components that render differently in a modal. */
export function useActiveScope() {
  return useSyncExternalStore(
    (listener) => {
      scopeListeners.add(listener);
      return () => scopeListeners.delete(listener);
    },
    activeScope,
    () => "app" as const,
  );
}

/** True on Apple platforms, false during SSR. */
export function useMac() {
  return useSyncExternalStore(
    () => () => {},
    () => /Mac|iPhone|iPad/.test(navigator.platform),
    () => false,
  );
}
