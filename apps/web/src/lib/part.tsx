import {
  type ComponentType,
  lazy,
  type ReactNode,
  Suspense,
  useState,
} from "react";

const parts = new Set<() => Promise<unknown>>();

/**
 * The inside of a dialog or panel, downloaded apart from the page. Once
 * `fetchParts` has brought it in it renders at once, like any component, so
 * a dialog can still focus its first field as it opens.
 */
export function part<P extends object>(
  load: () => Promise<ComponentType<P>>,
  fallback: ReactNode = null,
) {
  let ready: ComponentType<P> | undefined;
  const fetch = () =>
    load().then((component) => {
      ready = component;
      return { default: component };
    });
  const Later = lazy(fetch);
  parts.add(fetch);
  // biome-ignore lint/correctness/noComponentHookFactories: called once per dialog, at module level
  return function Part(props: P) {
    // Chosen once: arriving while it is open must not start it over.
    const [Now] = useState(() => ready);
    return Now ? (
      <Now {...props} />
    ) : (
      <Suspense fallback={fallback}>
        <Later {...props} />
      </Suspense>
    );
  };
}

/** Brings in every part once the page has settled, before anyone asks. */
export function fetchParts() {
  const start = () => {
    for (const fetch of parts) void fetch().catch(() => undefined);
  };
  // Safari has no idle callback.
  if (!window.requestIdleCallback) {
    const timer = setTimeout(start, 1500);
    return () => clearTimeout(timer);
  }
  const idle = window.requestIdleCallback(start, { timeout: 4000 });
  return () => window.cancelIdleCallback(idle);
}
