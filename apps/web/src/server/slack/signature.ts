import { createHmac, timingSafeEqual } from "node:crypto";

export function signSlackBody(
  secret: string,
  timestamp: string,
  bytes: Uint8Array,
) {
  return `v0=${createHmac("sha256", secret).update(`v0:${timestamp}:`).update(bytes).digest("hex")}`;
}

export function verifySlackSignature(
  headers: Headers,
  bytes: Uint8Array,
  secret: string,
  now = Date.now(),
) {
  const timestamp = headers.get("x-slack-request-timestamp") ?? "";
  const signature = headers.get("x-slack-signature") ?? "";
  return (
    /^\d{1,12}$/.test(timestamp) &&
    Math.abs(now / 1000 - Number(timestamp)) <= 300 &&
    /^v0=[0-9a-f]{64}$/.test(signature) &&
    timingSafeEqual(
      Buffer.from(signature),
      Buffer.from(signSlackBody(secret, timestamp, bytes)),
    )
  );
}
