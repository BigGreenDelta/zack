import {
  type LineContext,
  LineError,
  type Linked,
  type Listener,
} from "./line.ts";
import type { LineFileItem, LineUpload } from "./line-files.ts";

type Turn = { linkId: string; ref: string };
type Prepare = Turn & { parts: string[]; replyTo?: string; replyPart?: string };
type Upload = Pick<LineUpload, "name" | "mime" | "kind" | "data">;
type Put = Turn & Upload & { agentId: string; part: string };
type Send = Turn & { agentId: string; replyTo?: string; items: LineFileItem[] };
type Answer = Turn & { replyTo: string };
type Receipt = {
  id: string;
  agent: { handle: string; name: string };
  online: boolean;
  redacted: boolean;
  parts: string[];
};

const unavailable = () =>
  new LineError("files_unavailable", "File transfer is unavailable.");

export async function prepareLineFiles(
  ctx: LineContext,
  linked: Linked,
  input: Prepare,
): Promise<{ agentId: string; replyTo?: string } | Receipt> {
  throw unavailable();
}

export async function putLineFile(
  ctx: LineContext,
  linked: Linked,
  input: Put,
): Promise<{ id: string; size: number }> {
  throw unavailable();
}

export async function sendLineFiles(
  ctx: LineContext,
  linked: Linked,
  input: Send,
): Promise<Receipt> {
  throw unavailable();
}

export async function answerLineFile(
  ctx: LineContext,
  listener: Listener,
  input: Answer & Upload,
): Promise<{ id: string; linked: true }> {
  throw unavailable();
}

export async function answerLineText(
  ctx: LineContext,
  listener: Listener,
  input: Answer & { text: string },
): Promise<{ id: string; linked: true }> {
  throw unavailable();
}
