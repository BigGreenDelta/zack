import { useEffect, useState } from "react";
import { useT } from "../i18n";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { askWith } from "./second-yes";

/** The second yes before a closed project becomes visible to everyone. */
export function OpenProjects() {
  const t = useT();
  const [open, setOpen] = useState(false);
  const [question, setQuestion] = useState<{
    projects: string[];
    content: boolean;
    answer: (yes: boolean) => void;
  }>();
  useEffect(
    () =>
      askWith(
        (asked) =>
          new Promise((resolve) => {
            // One question at a time: a newer one answers the older with no.
            setQuestion((previous) => {
              previous?.answer(false);
              return { ...asked, answer: resolve };
            });
            setOpen(true);
          }),
      ),
    [],
  );
  const answer = (yes: boolean) => {
    question?.answer(yes);
    setOpen(false);
  };
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && answer(false)}
      title={
        question?.content
          ? t("groups.openContentTitle")
          : t("groups.openTitle", { count: question?.projects.length ?? 1 })
      }
      description={
        question?.content
          ? t("groups.openContentBody")
          : t("groups.openBody", { count: question?.projects.length ?? 1 })
      }
      className="sm:w-[min(460px,calc(100vw-32px))]"
    >
      <div className="flex flex-col gap-5 px-6 pt-2 pb-6">
        <ul className="flex flex-col gap-1.5">
          {question?.projects.map((name) => (
            <li key={name} className="text-body font-medium text-text">
              {name}
            </li>
          ))}
        </ul>
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={() => answer(false)}>
            {t("webUi.cancel")}
          </Button>
          <Button variant="danger" onClick={() => answer(true)}>
            {t("groups.openConfirm")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
