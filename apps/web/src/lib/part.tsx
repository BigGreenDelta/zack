import {
  type ComponentType,
  lazy,
  type ReactNode,
  Suspense,
  useEffect,
  useState,
} from "react";
import { type PlainKey, useT } from "../i18n";

let typed = "";
/** What was typed into `EarlyField` before the real field was there. */
export const typedEarly = () => typed;

/**
 * Stands in for a dialog's first field while its part is still on the way, so
 * the first keys after a shortcut are not lost.
 */
export function EarlyField({
  label,
  className,
}: {
  label: PlainKey;
  className: string;
}) {
  const t = useT();
  // Gone once the real field has it, or once the dialog is closed.
  useEffect(
    () => () => {
      typed = "";
    },
    [],
  );
  return (
    <input
      // biome-ignore lint/a11y/noAutofocus: the dialog's own first field
      autoFocus
      aria-label={t(label)}
      onChange={(event) => {
        typed = event.target.value;
      }}
      className={className}
    />
  );
}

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
