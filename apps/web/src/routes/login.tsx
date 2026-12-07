import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { authClient } from "../lib/auth-client";

export const Route = createFileRoute("/login")({ component: Login });
function Login() {
  const [email, setEmail] = useState("");
  const [code, setCode] = useState("");
  const [sent, setSent] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const navigate = useNavigate();
  return (
    <main className="mx-auto max-w-md p-6">
      <h1 className="text-xl font-semibold">Bei Zack anmelden</h1>
      <form
        className="mt-4 flex flex-col gap-3"
        onSubmit={async (event) => {
          event.preventDefault();
          setBusy(true);
          setError("");
          try {
            if (sent) {
              const result = await authClient.signIn.emailOtp({
                email,
                otp: code,
              });
              if (result.error)
                setError(result.error.message ?? "Anmeldung fehlgeschlagen.");
              else await navigate({ to: "/" });
            } else {
              const result = await authClient.emailOtp.sendVerificationOtp({
                email,
                type: "sign-in",
              });
              if (result.error)
                setError(
                  result.error.message ?? "Code konnte nicht gesendet werden.",
                );
              else setSent(true);
            }
          } catch {
            setError("Verbindung fehlgeschlagen.");
          } finally {
            setBusy(false);
          }
        }}
      >
        {sent ? (
          <label>
            Anmeldecode{" "}
            <input
              className="border"
              required
              inputMode="numeric"
              autoComplete="one-time-code"
              value={code}
              onChange={(e) => setCode(e.target.value)}
            />
          </label>
        ) : (
          <label>
            E-Mail{" "}
            <input
              className="border"
              type="email"
              required
              autoComplete="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
            />
          </label>
        )}
        <button className="border px-3 py-1" type="submit" disabled={busy}>
          {sent ? "Anmelden" : "Code senden"}
        </button>
        {sent && (
          <button
            type="button"
            disabled={busy}
            onClick={() => {
              setSent(false);
              setCode("");
              setError("");
            }}
          >
            Adresse ändern
          </button>
        )}
        {error && <p role="alert">{error}</p>}
      </form>
    </main>
  );
}
