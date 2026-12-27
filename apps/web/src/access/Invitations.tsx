import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { Language, OpInput } from "@zack/core";
import { formatDayMonth, languageNames, languages } from "@zack/i18n";
import { type FormEvent, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { errorText, op, opQuery } from "../lib/api";
import { playSound } from "../settings/sound";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Input } from "../ui/Input";
import { toast } from "../ui/Toast";

/**
 * The Team page's invitations, for owners: who has not signed in yet, and the
 * form to invite someone. With nobody waiting there is no list to look at, so
 * it opens on the form.
 */
export function InvitationsDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const t = useT();
  const [adding, setAdding] = useState(false);
  const { data } = useQuery({
    ...opQuery("invite.list", {}),
    // A mail goes out right after the invitation is saved; watch it land.
    refetchInterval: (query) =>
      query.state.data?.invitations.some(
        ({ delivery }) => delivery === "sending",
      )
        ? 2_000
        : false,
  });
  const invitations = data?.invitations ?? [];
  const form = adding || !invitations.length;
  /** Out of the form: back to the list, if there is one. */
  const leave = () => {
    setAdding(false);
    if (!invitations.length) onOpenChange(false);
  };
  return (
    <Dialog
      open={open && !!data}
      onOpenChange={(next) => {
        if (!next) setAdding(false);
        onOpenChange(next);
      }}
      title={t(
        form ? "webAccess.inviteDialogTitle" : "webAccess.invitationsHeading",
      )}
      description={form ? t("webAccess.inviteDialogHint") : undefined}
      className="sm:w-[min(520px,calc(100vw-32px))]"
    >
      {form && data ? (
        <InviteForm
          language={data.language}
          close={leave}
          sent={() => setAdding(false)}
        />
      ) : (
        <div className="flex flex-col gap-4 px-6 pt-3 pb-6">
          <ul className="flex flex-col divide-y divide-line">
            {invitations.map((invitation) => (
              <InvitationLine key={invitation.id} invitation={invitation} />
            ))}
          </ul>
          <Button
            variant="secondary"
            className="self-end"
            onClick={() => setAdding(true)}
          >
            {t("webAccess.inviteButton")}
          </Button>
        </div>
      )}
    </Dialog>
  );
}

/** The invited person appears on the Team page, so refresh it all. */
function useRefresh() {
  const queries = useQueryClient();
  return () => queries.invalidateQueries({ queryKey: ["op"] });
}

type Invitation = {
  id: string;
  email: string;
  name: string;
  invitedBy: string | null;
  issuedAt: string;
  delivery: "sent" | "sending" | "failed";
  expired: boolean;
};

function InvitationLine({ invitation }: { invitation: Invitation }) {
  const t = useT();
  const language = useLanguage();
  const onSettled = useRefresh();
  const resend = useMutation({
    mutationFn: (input: OpInput<"invite.resend">) => op("invite.resend", input),
    onSettled,
  });
  const withdraw = useMutation({
    mutationFn: (input: OpInput<"invite.withdraw">) =>
      op("invite.withdraw", input),
    onSettled,
  });
  const busy = resend.isPending || withdraw.isPending;
  const { email } = invitation;
  const date = formatDayMonth(language, new Date(invitation.issuedAt));
  return (
    <li className="flex items-center gap-3 py-3 first:pt-0 last:pb-0 max-sm:flex-wrap max-sm:gap-1">
      <div className="min-w-0 flex-1 max-sm:basis-full">
        <p className="truncate text-body font-medium">{email}</p>
        <p className="truncate text-meta text-text-2">
          {invitation.invitedBy
            ? t("webAccess.inviteMetaBy", {
                inviter: invitation.invitedBy,
                date,
              })
            : date}
          {invitation.delivery === "sending" && (
            <span> · {t("webAccess.inviteSending")}</span>
          )}
          {invitation.delivery === "failed" && (
            <span className="text-bernstein">
              {" "}
              · {t("webAccess.inviteFailed")}
            </span>
          )}
          {invitation.delivery === "sent" && invitation.expired && (
            <span className="text-bernstein">
              {" "}
              · {t("webAccess.inviteExpired")}
            </span>
          )}
        </p>
      </div>
      <div className="flex shrink-0 gap-1.5 max-sm:-ml-3">
        <Button
          variant="ghost"
          disabled={busy}
          onClick={() =>
            resend.mutate(
              { email },
              {
                onSuccess: () => {
                  playSound("success");
                  toast.success(t("webAccess.inviteResent", { email }));
                },
                onError: (error) => {
                  playSound("error");
                  toast.error(errorText(error, language));
                },
              },
            )
          }
        >
          {t("webAccess.inviteResend")}
        </Button>
        <Button
          variant="ghost"
          disabled={busy}
          onClick={() =>
            withdraw.mutate(
              { email },
              {
                onSuccess: () => {
                  playSound("success");
                  toast.success(t("webAccess.inviteWithdrawn", { email }));
                },
                onError: (error) => {
                  playSound("error");
                  toast.error(errorText(error, language));
                },
              },
            )
          }
        >
          {t("webAccess.inviteWithdraw")}
        </Button>
      </div>
    </li>
  );
}

function InviteForm({
  language: workspace,
  close,
  sent,
}: {
  language: Language;
  close: () => void;
  /** Saved: the list shows whether the mail went out. */
  sent: () => void;
}) {
  const t = useT();
  const uiLanguage = useLanguage();
  const [email, setEmail] = useState("");
  const [name, setName] = useState("");
  const [language, setLanguage] = useState<Language>(workspace);
  const [error, setError] = useState("");
  const invite = useMutation({
    mutationFn: (input: OpInput<"invite.create">) => op("invite.create", input),
    onSettled: useRefresh(),
  });
  const valid = /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim());

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!valid || invite.isPending) return;
    setError("");
    invite.mutate(
      {
        email: email.trim(),
        ...(name.trim() ? { name: name.trim() } : {}),
        language,
      },
      {
        onSuccess: (invitation) => {
          playSound("success");
          toast.success(t("webAccess.inviteSent", { email: invitation.email }));
          sent();
        },
        onError: (failure) => {
          playSound("error");
          setError(errorText(failure, uiLanguage));
        },
      },
    );
  }

  return (
    <form
      onSubmit={submit}
      noValidate
      className="flex flex-col gap-3.5 px-6 pt-4 pb-6"
    >
      <div className="flex flex-col gap-1.5">
        <label
          htmlFor="invite-email"
          className="text-eyebrow font-medium text-text-3"
        >
          {t("login.emailLabel")}
        </label>
        <Input
          id="invite-email"
          type="email"
          autoFocus
          required
          autoComplete="off"
          placeholder={t("login.emailPlaceholder")}
          aria-invalid={!!error}
          aria-describedby={error ? "invite-error" : undefined}
          value={email}
          onChange={(event) => setEmail(event.target.value)}
        />
      </div>
      <div className="flex flex-col gap-1.5">
        <label
          htmlFor="invite-name"
          className="text-eyebrow font-medium text-text-3"
        >
          {t("webAccess.inviteNameLabel")}
        </label>
        <Input
          id="invite-name"
          autoComplete="off"
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
      </div>
      <div className="flex flex-col gap-1.5">
        <span className="text-eyebrow font-medium text-text-3">
          {t("webAccess.inviteLanguageLabel")}
        </span>
        <div className="segmented w-fit">
          {languages.map((option) => (
            <button
              key={option}
              type="button"
              aria-pressed={language === option}
              onClick={() => setLanguage(option)}
              className="segment"
            >
              {option === "de"
                ? t("webAccess.langGerman")
                : option === "ru"
                  ? languageNames.ru
                  : t("webAccess.langEnglish")}
            </button>
          ))}
        </div>
      </div>
      <FieldMessage id="invite-error">{error}</FieldMessage>
      <div className="flex justify-end gap-2 pt-1">
        <Button variant="ghost" onClick={close}>
          {t("webUi.cancel")}
        </Button>
        <Button
          type="submit"
          variant="primary"
          disabled={!valid || invite.isPending}
        >
          {t("webAccess.inviteSend")}
        </Button>
      </div>
    </form>
  );
}
