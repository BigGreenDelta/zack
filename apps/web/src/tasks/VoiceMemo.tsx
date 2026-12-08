import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";

export function AudioPlayer({
  src,
  fileId,
  label = "Sprachnotiz abspielen",
}: ({ src: string; fileId?: never } | { src?: never; fileId: string }) & {
  label?: string;
}) {
  return (
    /* biome-ignore lint/a11y/useMediaCaption: the detail panel renders the full transcript as adjacent text */
    <audio
      aria-label={label}
      controls
      preload="none"
      src={src ?? `/api/v1/files/${fileId}?play=1`}
      className="h-10 w-full max-w-[360px]"
    />
  );
}

export function VoiceMemo({
  fileId,
  sourceId,
  num,
}: {
  fileId: string;
  sourceId: string;
  num: number;
}) {
  const me = useMe();
  const client = useQueryClient();
  const source = useQuery({
    ...opQuery("source.get", { id: sourceId, text: true }),
    refetchInterval: (query) =>
      query.state.data?.status === "processing" ? 2_000 : false,
  });
  const retry = useMutation({
    mutationFn: () => op("source.retry", { id: sourceId }),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: opKey("source.get") });
      void client.invalidateQueries({
        queryKey: opKey("task.get", { id: num }),
      });
    },
  });
  const memo = source.data;
  const canRetry =
    memo &&
    (memo.status === "failed" || memo.status === "untranscribed") &&
    (memo.createdBy === me.id || me.role === "owner");
  return (
    <section
      className="grid gap-2 rounded-card border border-line p-3"
      aria-label="Sprachnotiz"
    >
      <AudioPlayer fileId={fileId} />
      {memo?.text && (
        <details open>
          <summary className="cursor-pointer text-meta text-text-2">
            Transkript
          </summary>
          <p className="mt-1 whitespace-pre-wrap break-words text-body text-text-2">
            {memo.text}
          </p>
        </details>
      )}
      <p role="status" className="text-meta text-text-2">
        {memo?.status === "processing" &&
          (memo.text
            ? "Aufgabentext wird erstellt …"
            : "Sprachnotiz wird transkribiert …")}
        {memo?.status === "untranscribed" &&
          "Transkription nicht eingerichtet."}
        {memo?.status === "failed" && memo.error}
        {memo?.status === "ready" &&
          "Titel und Beschreibung kannst du direkt bearbeiten."}
        {source.isError && "Transkript konnte nicht geladen werden."}
      </p>
      {canRetry && (
        <Button
          variant="ghost"
          size="sm"
          className="justify-self-start"
          disabled={retry.isPending}
          onClick={() => retry.mutate()}
        >
          Erneut versuchen
        </Button>
      )}
      {retry.error && <FieldMessage>{errorText(retry.error)}</FieldMessage>}
    </section>
  );
}
