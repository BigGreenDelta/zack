import { renderToReactElement } from "@tiptap/static-renderer/pm/react";
import type { Language } from "@zack/i18n";
import { useLanguage } from "../i18n";
import { documentExtensions } from "../wiki/editor/extensions";
import { allowedHref } from "../wiki/editor/nodes";
import { storedDocument } from "./document";
import { linkComment, type TaskRefs } from "./task-links";
import "./text.css";

/** StaticDoc's schema, with inert checkboxes and independently scrolling tables. */
export function renderStored(
  source: string,
  language: Language,
  flattenTables = false,
  taskRefs?: TaskRefs,
) {
  return renderToReactElement({
    extensions: documentExtensions({}, language),
    content: linkComment(storedDocument(source), taskRefs),
    options: {
      markMapping: {
        rawInline: ({ children }) => children,
        link: ({ mark, children }) =>
          allowedHref(mark.attrs.href) ? (
            <a
              href={mark.attrs.href}
              target="_blank"
              rel="noopener noreferrer nofollow"
            >
              {children}
            </a>
          ) : (
            children
          ),
      },
      nodeMapping: {
        table: ({ node, children }) =>
          flattenTables ? (
            <p>{node.textBetween(0, node.content.size, " · ")}</p>
          ) : (
            <div className="tableWrapper">
              <table>
                <tbody>{children}</tbody>
              </table>
            </div>
          ),
        taskItem: ({ node, children }) => (
          <li data-type="taskItem" data-checked={node.attrs.checked}>
            <label>
              <input type="checkbox" checked={!!node.attrs.checked} disabled />
              <span />
            </label>
            <div>{children}</div>
          </li>
        ),
      },
    },
  });
}

export default function StaticText({
  source,
  taskRefs,
  compact,
  flattenTables,
}: {
  source: string;
  taskRefs?: TaskRefs;
  compact: boolean;
  flattenTables: boolean;
}) {
  const language = useLanguage();
  return (
    <div className="wiki-prose stored-text" data-compact={compact}>
      {renderStored(source, language, flattenTables, taskRefs)}
    </div>
  );
}
