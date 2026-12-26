import { Children, isValidElement, type ReactNode, useContext } from "react";
import { RequestLog } from "../inbox/RequestCards";
import { TaskRunHistory } from "./AgentRuns";
import { Comments } from "./panel/Comments";
import { History } from "./panel/History";
import { Links } from "./panel/Links";
import { TaskStand } from "./panel/Stand";
import { FullPage } from "./TaskDisplay";

const scroll =
  "scroll-fade relative flex min-h-0 min-w-0 flex-1 flex-col gap-5 overflow-y-auto overscroll-contain [scrollbar-gutter:stable] px-6 pt-1 pb-8 max-sm:px-5";

/** Keep one tree at every width so resizing never remounts the editor. */
export function TaskSections({ children }: { children: ReactNode }) {
  const full = useContext(FullPage);
  if (!full) return <div className={scroll}>{children}</div>;

  const main: ReactNode[] = [];
  const side: ReactNode[] = [];
  const logs: ReactNode[] = [];
  for (const child of Children.toArray(children)) {
    if (isValidElement<{ "data-task-fields"?: boolean }>(child)) {
      const { type } = child;
      if (child.props["data-task-fields"] || type === TaskStand) {
        side.push(child);
        continue;
      }
      if (
        type === History ||
        type === RequestLog ||
        type === TaskRunHistory ||
        type === Links
      ) {
        logs.push(child);
        continue;
      }
      if (type === Comments) {
        main.push(
          <div className="task-comments" key="comments">
            {child}
          </div>,
        );
        continue;
      }
    }
    main.push(child);
  }
  return (
    <div className={scroll}>
      <div className="task-columns">
        <div className="task-main">{main}</div>
        <aside className="task-side">
          {side}
          <div className="task-logs">{logs}</div>
        </aside>
      </div>
    </div>
  );
}
