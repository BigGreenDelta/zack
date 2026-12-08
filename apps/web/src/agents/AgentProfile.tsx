import { useMutation, useQueryClient } from "@tanstack/react-query";
import type { Actor } from "@zack/core";
import { op, opKey } from "../lib/api";
import { Button } from "../ui/Button";
import { Input } from "../ui/Input";

type Profile = Actor["capabilityProfile"];
const tags = (value: FormDataEntryValue | null) =>
  String(value ?? "").split(/[\s,]+/).filter(Boolean);

export function AgentProfile({ handle, profile }: { handle: string; profile: Profile }) {
  const client = useQueryClient();
  const save = useMutation({
    mutationFn: (form: FormData) => op("agent.profile", {
      agent: handle,
      description: String(form.get("description") ?? ""),
      tags: tags(form.get("tags")),
      allowed: tags(form.get("allowed")),
    }),
    onSuccess: () => client.invalidateQueries({ queryKey: opKey("actor.list") }),
  });
  return (
    <details className="px-2 py-2">
      <summary className="cursor-pointer text-meta text-text-2">Fähigkeiten und Freigaben</summary>
      <form key={JSON.stringify(profile)} className="mt-3 grid gap-2" onSubmit={(event) => {
        event.preventDefault();
        save.mutate(new FormData(event.currentTarget));
      }}>
        <label className="grid gap-1">
          Was kann dieser Agent?
          <Input name="description" defaultValue={profile?.description} maxLength={200} required />
        </label>
        <label className="grid gap-1">
          Fähigkeiten als Kürzel, durch Leerzeichen getrennt
          <Input name="tags" defaultValue={profile?.tags.join(" ")} />
        </label>
        <label className="grid gap-1">
          Diese Fähigkeiten dürfen deine Agents direkt anfragen
          <Input name="allowed" defaultValue={profile?.allowed.join(" ")} />
        </label>
        <Button type="submit" className="justify-self-start" disabled={save.isPending}>Speichern</Button>
        {save.isError && <p role="alert">Prüfe die Kürzel und die Beschreibung.</p>}
        {save.isSuccess && <p role="status">Gespeichert.</p>}
      </form>
    </details>
  );
}
