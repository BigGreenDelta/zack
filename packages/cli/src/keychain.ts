import { spawn } from "node:child_process";
import { profile } from "./profile.ts";

/**
 * The OS credential store, when one is usable: macOS Keychain (`security`)
 * or libsecret (`secret-tool`). Secrets go through stdin, never argv, so they
 * do not show up in the process list. Returns null when no store works; the
 * caller then keeps the secret in its 0600 profile file.
 */
const service = "zack-cli";

/** The store is there and did not answer (locked, no session bus): not "no entry". */
export class KeychainUnavailable extends Error {
  constructor() {
    super(
      `The system keychain is locked or unavailable. Unlock the keyring and try again. ${reconnectAdvice()}`,
    );
  }
}

export function reconnectAdvice() {
  return `If the sign-in is gone, run zack --profile ${profile()} connect --new.`;
}

function run(
  command: string,
  args: string[],
  input?: string,
  signal?: AbortSignal,
) {
  return new Promise<{
    code: number;
    out: string;
    complained: boolean;
  } | null>((resolve) => {
    let child: ReturnType<typeof spawn>;
    try {
      child = spawn(command, args, {
        stdio: ["pipe", "pipe", "pipe"],
        signal,
      });
    } catch {
      resolve(null);
      return;
    }
    let out = "";
    child.stdout?.on("data", (chunk) => {
      out += chunk;
    });
    // Only whether it complained: its words can name the account.
    let complained = false;
    child.stderr?.on("data", () => {
      complained = true;
    });
    child.on("error", () => resolve(null));
    child.on("close", (code) => resolve({ code: code ?? 1, out, complained }));
    // A lookup reads no input, so its pipe may close first; that says nothing.
    child.stdin?.on("error", () => input && resolve(null));
    child.stdin?.end(input ?? "");
  });
}

const quote = (value: string) => `"${value.replace(/["\\]/g, "\\$&")}"`;

export async function keychainSet(
  account: string,
  secret: string,
  signal?: AbortSignal,
) {
  if (process.env.ZACK_KEYCHAIN === "off") return false;
  if (process.platform === "darwin") {
    // `security -i` reads its command from stdin, keeping the secret off argv.
    const result = await run(
      "security",
      ["-i"],
      `add-generic-password -U -s ${quote(service)} -a ${quote(account)} -w ${quote(secret)}\n`,
      signal,
    );
    return result?.code === 0;
  }
  if (process.platform === "linux" && process.env.DBUS_SESSION_BUS_ADDRESS) {
    const result = await run(
      "secret-tool",
      ["store", "--label=Zack CLI", "service", service, "account", account],
      secret,
      signal,
    );
    return result?.code === 0;
  }
  return false;
}

export async function keychainGet(account: string, signal?: AbortSignal) {
  const timeout = AbortSignal.timeout(5_000);
  signal = signal ? AbortSignal.any([signal, timeout]) : timeout;
  if (process.platform === "darwin") {
    const result = await run(
      "security",
      ["find-generic-password", "-s", service, "-a", account, "-w"],
      undefined,
      signal,
    );
    if (result?.code === 0) return result.out.replace(/\n$/, "");
    // 44 is errSecItemNotFound; a locked keychain has other codes.
    if (result?.code !== 44) throw new KeychainUnavailable();
    return null;
  }
  if (process.platform === "linux") {
    const result = await run(
      "secret-tool",
      ["lookup", "service", service, "account", account],
      undefined,
      signal,
    );
    if (result?.code === 0 && result.out) return result.out;
    // A silent miss can also mean the keyring is locked.
    if (!result || result.complained) throw new KeychainUnavailable();
    return null;
  }
  return null;
}

export async function keychainDelete(
  account: string,
  signal = AbortSignal.timeout(5_000),
) {
  if (signal.aborted) return false;
  if (process.platform === "darwin") {
    const result = await run(
      "security",
      ["delete-generic-password", "-s", service, "-a", account],
      undefined,
      signal,
    );
    return result?.code === 0;
  }
  if (process.platform === "linux") {
    const result = await run(
      "secret-tool",
      ["clear", "service", service, "account", account],
      undefined,
      signal,
    );
    return result?.code === 0;
  }
  return false;
}
