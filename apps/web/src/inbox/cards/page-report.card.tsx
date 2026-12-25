import { useNavigate } from "@tanstack/react-router";
import { pageCard, type ReportCard } from "@zack/core/inbox-cards";
import { useT } from "../../i18n";
import { fitTo } from "../../lib/limits";
import { useMe } from "../../shell/data";
import { useTaskActions } from "../../tasks/actions";
import type { Card, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * Somebody found a page wrong or incomplete, or searched and found nothing.
 * The same report again only raises the count. A task of one's own settles it,
 * or it is dismissed.
 */

const own = (item: InboxItem) => pageCard(item.meta)?.kind === "doc_report";

function useCards(items: InboxItem[]): Card[] {
  const t = useT();
  const me = useMe();
  const navigate = useNavigate();
  const actions = useTaskActions();
  return items.filter(own).map((item): Card => {
    const { doc, docTitle, text, looked, count, by } = item.meta as ReportCard;
    const open = doc
      ? () => void navigate({ to: "/wiki/$slug", params: { slug: doc } })
      : undefined;
    const clear = (action: string) => ({
      name: "inbox.clear" as const,
      input: { id: item.id, action },
    });
    const about = [
      text,
      t("pageReview.reportedBy", {
        who: by.map((handle) => `@${handle}`).join(", "),
      }),
      looked && `${t("pageReview.looked")}: ${looked}`,
      doc && `[[${doc}]]`,
    ]
      .filter(Boolean)
      .join("\n\n");
    return {
      key: item.card,
      type: "page-report",
      at: item.createdAt,
      eyebrow: t("pageReview.reportEyebrow"),
      from: { handle: by[0], kind: item.fromKind ?? null },
      title: docTitle ?? t("pageReview.reportTitleNoPage"),
      detail: (
        <div className="flex flex-col gap-3">
          <p className="whitespace-pre-wrap text-[16px] leading-6 text-text [overflow-wrap:anywhere]">
            {text}
          </p>
          {looked && (
            <div>
              <p className="text-meta font-semibold text-text-2">
                {t("pageReview.looked")}
              </p>
              <p className="whitespace-pre-wrap text-[14px] leading-5 text-text-2 [overflow-wrap:anywhere]">
                {looked}
              </p>
            </div>
          )}
          {count > 1 && (
            <p className="text-meta text-text-2">
              {t("pageReview.reportedTimes", {
                count,
                who: by.map((handle) => `@${handle}`).join(", "),
              })}
            </p>
          )}
        </div>
      ),
      unfolded: true,
      open,
      options: [
        {
          label: t("pageReview.writeTask"),
          tone: "primary",
          swipe: "right",
          run: () =>
            actions.run({
              name: "task.create",
              input: {
                title: fitTo(
                  docTitle
                    ? t("pageReview.taskTitle", { page: docTitle })
                    : t("pageReview.taskTitleNoPage", {
                        text: text.split("\n")[0],
                      }),
                  120,
                ),
                body: about,
                assignee: me.handle,
              },
              chain: [clear("task")],
              undoLabel: t("pageReview.taskWritten"),
            }),
        },
        {
          label: t("pageReview.dismiss"),
          swipe: "left",
          run: () =>
            actions.run({
              ...clear("dismissed"),
              undoLabel: t("pageReview.dismissed"),
            }),
        },
        ...(open
          ? [
              {
                label: t("pageReview.openPage"),
                step: true,
                run: async () => open(),
              },
            ]
          : []),
      ],
      items: [item],
    };
  });
}

export const cardType: CardType = {
  id: "page-report",
  groupKey: (item) => (own(item) ? item.card : null),
  useCards,
};
