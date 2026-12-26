import { useLayoutEffect, useRef } from "react";
import { useT } from "../../i18n";
import { Button } from "../../ui/Button";

export function DescriptionConflict({
  choose,
}: {
  choose: (keep: boolean) => void;
}) {
  const t = useT();
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[16px] bg-bernstein/10 px-4 py-3 text-meta shadow-[inset_0_0_0_1px_rgb(from_var(--color-bernstein)_r_g_b/0.38)]"
    >
      <span className="min-w-40 flex-1 text-text">
        {t("webTasks.descriptionChanged")}
      </span>
      <span className="flex gap-1.5">
        <Button size="sm" onClick={() => choose(false)}>
          {t("webWiki.neueFassungLaden")}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => choose(true)}>
          {t("webWiki.meineBehalten")}
        </Button>
      </span>
    </div>
  );
}

/** Follow the line being edited even when several other lines change. */
export function mapOffset(before: string, after: string, pos: number) {
  const start = before.lastIndexOf("\n", pos - 1) + 1;
  const line = before.slice(start).split("\n", 1)[0];
  let offset = 0;
  let nearest = pos;
  let distance = Infinity;
  for (const candidate of after.split("\n")) {
    if (candidate === line && Math.abs(offset - start) < distance) {
      distance = Math.abs(offset - start);
      nearest = offset + pos - start;
    }
    offset += candidate.length + 1;
  }
  return nearest;
}

export function useDraftSelection() {
  const input = useRef<HTMLTextAreaElement>(null);
  const selection = useRef<() => void>(null);
  const remember = (next: string) => {
    const el = input.current;
    if (!el || document.activeElement !== el || el.value === next) return;
    const from = mapOffset(el.value, next, el.selectionStart);
    const to = mapOffset(el.value, next, el.selectionEnd);
    const direction = el.selectionDirection;
    selection.current = () => {
      if (el.value === next) el.setSelectionRange(from, to, direction);
    };
  };
  useLayoutEffect(() => {
    selection.current?.();
    selection.current = null;
  });
  return { input, remember };
}
