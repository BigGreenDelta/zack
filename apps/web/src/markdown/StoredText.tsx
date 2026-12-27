import { markdownText } from "@zack/core/markdown-text";
import {
  Component,
  lazy,
  memo,
  type ReactNode,
  Suspense,
  useEffect,
  useRef,
  useState,
} from "react";
import { cx } from "../ui/cx";
import type { TaskRefs } from "./task-links";

const StaticText = lazy(() => import("./StaticText"));

class PlainOnError extends Component<{ source: string; children: ReactNode }> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? this.props.source : this.props.children;
  }
}

/** Only parse comments as they approach the visible part of a long thread. */
export const StoredText = memo(function StoredText({
  children: source,
  taskRefs,
  compact = false,
  preview = false,
  flattenTables = false,
  className,
}: {
  children: string;
  taskRefs?: TaskRefs;
  compact?: boolean;
  preview?: boolean;
  flattenTables?: boolean;
  className?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    if (preview || !ref.current) return;
    if (typeof IntersectionObserver === "undefined") return setVisible(true);
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting) {
          observer.disconnect();
          setVisible(true);
        }
      },
      { rootMargin: "200px" },
    );
    observer.observe(ref.current);
    return () => observer.disconnect();
  }, [preview]);
  return (
    <div
      ref={ref}
      className={cx("min-w-0 whitespace-pre-wrap wrap-anywhere", className)}
    >
      {preview ? (
        markdownText(source)
      ) : visible ? (
        <PlainOnError key={source} source={source}>
          <Suspense fallback={source}>
            <StaticText
              source={source}
              taskRefs={taskRefs}
              compact={compact}
              flattenTables={flattenTables}
            />
          </Suspense>
        </PlainOnError>
      ) : (
        source
      )}
    </div>
  );
});
