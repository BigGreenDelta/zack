type Flush = () => Promise<boolean>;

// The palette lives outside the open panel and can also target a list row.
let panel: { num: number; flush: Flush } | undefined;

export function registerPanelFlush(num: number, flush: Flush) {
  panel = { num, flush };
  return () => {
    if (panel?.flush === flush) panel = undefined;
  };
}

export async function finishTask(num: number, action: () => unknown) {
  if (panel?.num === num && !(await panel.flush())) return;
  await action();
}
