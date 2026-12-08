import { generateKeyPairSync, randomUUID } from "node:crypto";
import { link, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { hostname } from "node:os";
import { join } from "node:path";
import type { OpInput, OpName, OpOutput } from "@zack/core";
import { CompactEncrypt, compactDecrypt, importJWK, type JWK } from "jose";
import {
  type Credentials,
  directory,
  invoke,
  profile,
  saveJson,
} from "./client.ts";
import { Usage } from "./commands.ts";
import { FakeStore, type KeyStore, OnePassword } from "./key-store.ts";

export async function deviceKey(dir = directory) {
  const path = join(dir, `keys-${profile()}.jwk`);
  try {
    return JSON.parse(await readFile(path, "utf8")) as JWK;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT")
      throw new Error("Could not read the local device key.");
  }
  await mkdir(dir, { recursive: true, mode: 0o700 });
  const temp = `${path}.${randomUUID()}`;
  const key = generateKeyPairSync("x25519").privateKey.export({
    format: "jwk",
  });
  try {
    await writeFile(temp, JSON.stringify(key), { mode: 0o600, flag: "wx" });
    try {
      await link(temp, path);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
    }
  } finally {
    await rm(temp, { force: true });
  }
  return JSON.parse(await readFile(path, "utf8")) as JWK;
}
export async function deviceInfo() {
  return {
    device: (await deviceKey()).x,
    machine: hostname()
      .toLowerCase()
      .replace(/[^a-z0-9-]/g, "-")
      .slice(0, 80),
  };
}
export type Call = <N extends OpName>(
  name: N,
  input: OpInput<N>,
) => Promise<OpOutput<N>>;
export async function releaseKey(
  call: Call,
  store: KeyStore,
  provider: string,
  id: string,
) {
  await store.check();
  if (provider !== "fake" && provider !== "1password")
    throw new Error("Unknown key store.");
  const grant = await call("key.reserve", { id, provider });
  if (grant.store !== provider)
    throw new Error("Configure the same key store as the workspace.");
  const recipient = await importJWK(
    { kty: "OKP", crv: "X25519", x: grant.device },
    "ECDH-ES",
  );
  const token = await store.release(grant);
  try {
    const envelope = await new CompactEncrypt(new TextEncoder().encode(token))
      .setProtectedHeader({ alg: "ECDH-ES", enc: "A256GCM", kid: id })
      .encrypt(recipient);
    return await call("key.deliver", { id, envelope });
  } catch {
    throw new Error(
      `Delivery was not confirmed. ${await store.revoke(id)} Request fresh access.`,
    );
  }
}
export async function runKey(
  call: Call,
  store: KeyStore,
  provider: string,
  bundle: string,
  command: string[],
  dir = directory,
) {
  await store.check();
  const key = await deviceKey(dir);
  if (!key.x) throw new Error("Invalid device key.");
  const grant = await call("key.pickup", { bundle, device: key.x });
  if (grant.store !== provider)
    throw new Error("Configure the same key store as the workspace.");
  const path = join(dir, `key-delivery-${grant.id}.json`);
  let envelope: string;
  try {
    envelope = JSON.parse(await readFile(path, "utf8"));
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT")
      throw new Error("Could not read the device envelope.");
    const receipt = await call("secret.get", { ref: grant.ref });
    if (!receipt.value) throw new Error("The device envelope is unavailable.");
    envelope = receipt.value;
    await saveJson(path, envelope);
  }
  const { plaintext, protectedHeader } = await compactDecrypt(
    envelope,
    await importJWK(key, "ECDH-ES"),
    {
      keyManagementAlgorithms: ["ECDH-ES"],
      contentEncryptionAlgorithms: ["A256GCM"],
    },
  );
  if (protectedHeader.kid !== grant.id)
    throw new Error("Grant and device envelope do not match.");
  return store.run(grant, new TextDecoder().decode(plaintext), command);
}
export function localStore() {
  const provider = process.env.ZACK_KEY_STORE;
  if (provider === "fake")
    return {
      provider,
      store: new FakeStore(
        process.env.ZACK_FAKE_STORE_DIR ?? join(directory, "demo-store"),
      ),
    };
  if (provider === "1password") return { provider, store: new OnePassword() };
  throw new Error("Configure ZACK_KEY_STORE on this machine.");
}
export async function localKeys(credentials: Credentials, args: string[]) {
  const [action, value, ...rest] = args;
  function call<N extends OpName>(name: N, input: OpInput<N>) {
    return invoke(credentials, name, input) as Promise<OpOutput<N>>;
  }
  const { provider, store } = localStore();

  if (action === "release" && value && !rest.length) {
    await releaseKey(call, store, provider, value);
    console.log("Released to the requesting device.");
    return;
  }
  if (action === "run" && value && rest[0] === "--" && rest.length > 1) {
    process.exitCode = await runKey(
      call,
      store,
      provider,
      value,
      rest.slice(1),
    );
    return;
  }
  throw new Usage(
    "Use zack keys release <request> or zack keys run <bundle> -- <program>.",
  );
}
