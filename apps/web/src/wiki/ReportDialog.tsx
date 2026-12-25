import { fieldLimits } from "@zack/core/text-limits";
import { type FormEvent, useId, useState } from "react";
import { useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { fitTo } from "../lib/limits";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Textarea } from "../ui/Input";
import { toast } from "../ui/Toast";

type Props = {
  /** The page it is about; without one a search found nothing. */
  page?: { slug: string; title: string };
  /** What was searched for. */
  looked?: string;
};

/** "Something is missing or wrong here": one text for whoever looks after it. */
export function ReportDialog({
  open,
  onOpenChange,
  ...props
}: Props & { open: boolean; onOpenChange: (open: boolean) => void }) {
  const t = useT();
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("pageReview.report")}
      description={props.page?.title}
      className="w-[min(480px,calc(100vw-32px))]"
    >
      <ReportForm {...props} onDone={() => onOpenChange(false)} />
    </Dialog>
  );
}

function ReportForm({ page, looked, onDone }: Props & { onDone: () => void }) {
  const t = useT();
  const id = useId();
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const send = async (event: FormEvent) => {
    event.preventDefault();
    if (!text.trim() || busy) return;
    setBusy(true);
    try {
      const { recipient } = await op("doc.report", {
        text: text.trim(),
        doc: page?.slug,
        looked: looked && fitTo(looked, fieldLimits.pageReportLooked),
      });
      toast(t("pageReview.reportSent", { who: recipient }));
      onDone();
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
    }
  };
  return (
    <form onSubmit={send} className="flex flex-col gap-3 p-5">
      <label htmlFor={id} className="text-meta font-medium text-text-2">
        {t(page ? "pageReview.reportLabel" : "pageReview.missingLabel")}
      </label>
      <Textarea
        id={id}
        value={text}
        maxLength={fieldLimits.pageReport}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? `${id}-error` : undefined}
        onChange={(event) => {
          setText(event.target.value);
          setError(null);
        }}
        className="min-h-24 py-2.5"
      />
      <FieldMessage id={`${id}-error`}>{error}</FieldMessage>
      <div className="flex justify-end">
        <Button type="submit" variant="primary" disabled={!text.trim() || busy}>
          {t("pageReview.send")}
        </Button>
      </div>
    </form>
  );
}

/** Under a search without results. */
export function ReportMissing({ query }: { query: string }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        className="press touch-hit mt-2 block rounded-[6px] font-medium text-text-2 underline decoration-line-strong underline-offset-4 outline-none hover-fine:text-text focus-visible:outline-solid"
      >
        {t("pageReview.reportMissing")}
      </button>
      <ReportDialog
        open={open}
        onOpenChange={setOpen}
        looked={t("pageReview.searchedWiki", { query })}
      />
    </>
  );
}
