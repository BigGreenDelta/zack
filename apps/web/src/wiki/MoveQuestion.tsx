import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { useRights } from "../groups/rights";
import { useT } from "../i18n";
import { opQuery } from "../lib/api";
import { useProjects } from "../shell/data";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { askMoveWith, type MoveQuestion as Question } from "./move-question";

type Asked = Question & {
  /** The groups that have the project; undefined: not for this person to know. */
  groups?: string[];
  answer: (yes: boolean) => void;
};

/** "Move 214 pages to Garden?", when other people can read them there. */
export function MoveQuestion() {
  const t = useT();
  const client = useQueryClient();
  const { bySlug } = useProjects();
  const { owner, mayShare } = useRights();
  const [open, setOpen] = useState(false);
  const [question, setQuestion] = useState<Asked>();
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(
    () =>
      askMoveWith(async (asked) => {
        // The server refuses this to anybody else, and says why.
        if (asked.forEveryone && !owner) return true;
        const project = asked.project ? bySlug.get(asked.project) : undefined;
        const access =
          !asked.forEveryone && project && mayShare(project)
            ? await client
                .fetchQuery(
                  opQuery("access.explain", { project: project.slug }),
                )
                .catch(() => undefined)
            : undefined;
        const groups = access?.groups
          .filter(({ level }) => level !== "none")
          .map(({ name }) =>
            name === "Everyone" ? t("groups.everyone") : name,
          );
        return new Promise((answer) => {
          // One question at a time: a newer one answers the older with no.
          setQuestion((previous) => {
            previous?.answer(false);
            return { ...asked, groups, answer };
          });
          setOpen(true);
        });
      }),
    [client, bySlug, owner, mayShare, t],
  );
  const answer = (yes: boolean) => {
    question?.answer(yes);
    setOpen(false);
  };
  const count = question?.pages ?? 1;
  const place = question?.project
    ? (bySlug.get(question.project)?.name ?? question.project)
    : t("webWiki.allgemein");
  const { groups } = question ?? {};
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && answer(false)}
      title={t("groups.movePagesTitle", { count, place })}
      description={
        question?.forEveryone
          ? t("groups.movePagesEveryone", { count })
          : !groups
            ? t("groups.movePagesProject", { count, place })
            : groups.length
              ? t("groups.movePagesGroups", { count, who: groups.join(", ") })
              : t("groups.movePagesOwner", { count })
      }
      initialFocus={cancel}
      className="sm:w-[min(460px,calc(100vw-32px))]"
    >
      <div className="flex justify-end gap-2 px-6 pt-3 pb-6">
        <Button ref={cancel} variant="ghost" onClick={() => answer(false)}>
          {t("webUi.cancel")}
        </Button>
        <Button
          variant={question?.forEveryone ? "danger" : "primary"}
          onClick={() => answer(true)}
        >
          {t(
            question?.forEveryone
              ? "groups.movePagesOpen"
              : "groups.movePagesConfirm",
          )}
        </Button>
      </div>
    </Dialog>
  );
}
