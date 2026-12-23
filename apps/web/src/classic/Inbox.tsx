import { useQuery } from "@tanstack/react-query";
import { useT } from "../i18n";
import { Stack } from "../inbox/Stack";
import { inboxWhileOpen, useInboxCount } from "../shell/data";
import { PageColumn, PageHeader } from "../shell/PageHeader";

/** Classic's Inbox: the pile as a page of its own. */
export function ClassicInbox({ focus }: { focus?: string }) {
  const t = useT();
  const items = useQuery(inboxWhileOpen).data ?? [];
  const count = useInboxCount();
  return (
    <PageColumn className="flex min-h-full flex-col overflow-x-clip pb-10">
      <PageHeader
        className="max-md:portrait:[@media(max-height:640px)]:sr-only"
        title={t("inbox.title")}
        meta={count > 0 ? t("inbox.waiting", { count }) : t("inbox.none")}
      />
      <div className="flex w-full max-w-[600px] flex-1 flex-col">
        <Stack items={items} focus={focus} expanded page />
      </div>
    </PageColumn>
  );
}
