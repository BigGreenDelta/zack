import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useId } from "react";
import { op } from "../lib/api";
import { Button } from "../ui/Button";
import { FieldMessage } from "../ui/Input";
import { toast } from "../ui/Toast";
import {
  clearPushDevice,
  enablePush,
  localPushQuery,
  localPushSubscription,
  pushDevicesQuery,
  usePushDevices,
} from "./push-device";

export function PushSettings() {
  const titleId = useId();
  const client = useQueryClient();
  const { support, list, local, current } = usePushDevices();
  const publicKey = list.data?.publicKey;
  const blocked =
    support === "supported" && Notification.permission === "denied";
  const refresh = async () => {
    await Promise.all([
      client.invalidateQueries({ queryKey: pushDevicesQuery.queryKey }),
      client.invalidateQueries({ queryKey: localPushQuery.queryKey }),
    ]);
  };
  const mutation = useMutation({
    mutationFn: async (
      action: { type: "enable" } | { type: "remove" | "test"; id: string },
    ) => {
      if (action.type === "enable" && publicKey) {
        const permission = await enablePush(publicKey);
        if (permission === "granted") toast("Benachrichtigungen aktiviert.");
      }
      if (action.type === "remove") {
        await op("push.unsubscribe", { id: action.id });
        if (action.id === current?.id) {
          const subscription = await localPushSubscription();
          if (subscription) await clearPushDevice(subscription);
        }
      }
      if (action.type === "test") {
        await op("push.test", { id: action.id });
        toast("Testbenachrichtigung angefordert.");
      }
    },
    onSettled: refresh,
  });

  // Keep the permission request in the button's activation handler. React
  // Query can defer a mutation, for example until the device is online.
  const activate = () => {
    if (Notification.permission === "default") {
      void Notification.requestPermission().then(
        () => mutation.mutate({ type: "enable" }),
        () => toast("Berechtigung konnte nicht abgefragt werden."),
      );
    } else mutation.mutate({ type: "enable" });
  };

  let status: string | undefined;
  if (list.isError) status = "Geräte konnten nicht geladen werden.";
  else if (publicKey === null)
    status = "Push ist auf diesem Server deaktiviert.";
  else if (support === "install")
    status =
      "Wähle in Safari „Zum Home-Bildschirm hinzufügen“ und öffne Zack dort.";
  else if (support === "unsupported")
    status = "Dieser Browser unterstützt keine Push-Benachrichtigungen.";
  else if (blocked)
    status = "Erlaube Benachrichtigungen in den Einstellungen deines Browsers.";
  else if (current) status = "Auf diesem Gerät aktiv.";

  return (
    <section aria-labelledby={titleId} className="flex flex-col gap-2">
      <h3 id={titleId} className="text-eyebrow font-semibold text-text-3">
        Benachrichtigungen
      </h3>
      {status && <p className="text-meta text-text-2">{status}</p>}
      {publicKey &&
        support === "supported" &&
        !blocked &&
        !current &&
        !local.isPending && (
          <div>
            <Button disabled={mutation.isPending} onClick={activate}>
              Auf diesem Gerät aktivieren
            </Button>
          </div>
        )}
      {!!list.data?.devices.length && (
        <ul className="divide-y divide-line">
          {list.data.devices.map((device) => (
            <li
              key={device.id}
              className="flex flex-wrap items-center justify-between gap-2 py-1.5"
            >
              <span className="min-w-0 break-words text-meta text-text-2">
                {device.device}
                {device.id === current?.id ? " (dieses Gerät)" : ""}
              </span>
              <div className="flex gap-1">
                {publicKey && (
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={mutation.isPending}
                    aria-label={`Test senden an ${device.device}`}
                    onClick={() =>
                      mutation.mutate({ type: "test", id: device.id })
                    }
                  >
                    Test senden
                  </Button>
                )}
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={mutation.isPending}
                  aria-label={`${device.device} ausschalten`}
                  onClick={() =>
                    mutation.mutate({ type: "remove", id: device.id })
                  }
                >
                  Ausschalten
                </Button>
              </div>
            </li>
          ))}
        </ul>
      )}
      <FieldMessage>
        {mutation.isError
          ? "Benachrichtigungen konnten nicht geändert werden."
          : null}
      </FieldMessage>
    </section>
  );
}
