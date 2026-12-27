import { useNavigate } from "@tanstack/react-router";
import { createContext, useContext } from "react";
import { useT } from "../i18n";
import { useShortcut } from "../keyboard/registry";
import { Tooltip } from "../ui/Tooltip";
import { taskId } from "./model";
import { plainClick } from "./task-link";

export const FullPage = createContext(false);

function page(num: number) {
  return { to: "/alle/$ref", params: { ref: taskId(num) } } as const;
}

export function TaskKey({ num }: { num: number }) {
  const t = useT();
  const navigate = useNavigate();
  if (useContext(FullPage)) return taskId(num);
  return (
    <Tooltip content={t("webTasks.openFullPage")} shortcut="task.fullPage">
      <a
        href={`/tasks/${taskId(num)}`}
        className="inline-flex min-h-8 items-center underline-offset-4 hover:text-text hover:underline focus-visible:text-text focus-visible:underline max-sm:min-h-11 max-sm:min-w-11 pointer-coarse:min-h-11"
        onClick={(event) => {
          if (!plainClick(event)) return;
          event.preventDefault();
          void navigate(page(num));
        }}
      >
        {taskId(num)}
      </a>
    </Tooltip>
  );
}

export function useTaskDisplay(num: number) {
  const full = useContext(FullPage);
  const navigate = useNavigate();
  const t = useT();
  const label = t(full ? "webTasks.openInPanel" : "webTasks.openFullPage");
  const toggle = () =>
    void navigate(full ? { to: "/alle", search: { t: num } } : page(num));
  return { full, label, toggle };
}

export function DisplayControl({ num }: { num: number }) {
  const { full, label, toggle } = useTaskDisplay(num);
  useShortcut("task.fullPage", toggle, { scope: "panel" });
  if (!full) return null;
  return (
    <Tooltip content={label} shortcut="task.fullPage">
      <button
        type="button"
        aria-label={label}
        onClick={toggle}
        className="press grid size-9 place-items-center rounded-full text-text-2 hover:bg-fill-2 hover:text-text max-sm:size-11 pointer-coarse:size-11"
      >
        <svg
          width="17"
          height="17"
          viewBox="0 0 16 16"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.4"
          aria-hidden="true"
        >
          <rect x="1.5" y="2" width="13" height="12" rx="2" />
          <path d="M9.5 2v12" />
        </svg>
      </button>
    </Tooltip>
  );
}
