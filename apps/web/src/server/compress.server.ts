import { Readable } from "node:stream";
import type { ReadableStream as NodeReadableStream } from "node:stream/web";
import { constants, createBrotliCompress, createGzip } from "node:zlib";
import { defineMiddleware } from "nitro/h3";

// Pages and the operations they call. What carries a sign-in token or a secret
// keeps its length to itself, MCP and downloads keep their bytes, and an event
// stream has to arrive event by event.
const paths =
  /^\/(?!api\/|mcp|\.well-known\/|login|willkommen|verbinden)|^\/api\/v1\/op\/(?!(?:key|secret|token|connection|invite)\.)/;
const types = /^(?:text\/html|application\/json)\b/;
const smallest = 1024;

/** The path as the router reads it, so `key%2Ereveal` is `key.reveal` here too. */
function path(url: string) {
  try {
    return decodeURIComponent(new URL(url).pathname);
  } catch {
    return "/api/";
  }
}

/** The best encoding the client accepts; Brotli is a fifth smaller on pages. */
export function acceptedEncoding(header: string | null) {
  const accepted = new Set(
    (header ?? "")
      .toLowerCase()
      .split(",")
      .map((part) => part.trim())
      .filter((part) => !/;\s*q=0(?:\.0*)?$/.test(part))
      .map((part) => part.split(";")[0]?.trim()),
  );
  return accepted.has("br") ? "br" : accepted.has("gzip") ? "gzip" : null;
}

/**
 * Compresses a page or an operation's answer on its way out. Every chunk is
 * flushed, so a page that streams still paints as it is rendered.
 */
export function compressed(request: Request, response: Response): Response {
  const { headers, body } = response;
  if (
    !body ||
    request.method === "HEAD" ||
    headers.has("content-encoding") ||
    !types.test(headers.get("content-type") ?? "") ||
    !paths.test(path(request.url))
  )
    return response;
  const next = new Headers(headers);
  const vary = headers.get("vary");
  if (!/\baccept-encoding\b/i.test(vary ?? ""))
    next.set("vary", vary ? `${vary}, Accept-Encoding` : "Accept-Encoding");
  const encoding = acceptedEncoding(request.headers.get("accept-encoding"));
  const length = Number(headers.get("content-length") ?? Number.NaN);
  const init = {
    status: response.status,
    statusText: response.statusText,
    headers: next,
  };
  if (!encoding || length < smallest) return new Response(body, init);
  next.set("content-encoding", encoding);
  next.delete("content-length");
  const etag = next.get("etag");
  if (etag && !etag.startsWith("W/")) next.set("etag", `W/${etag}`);
  const encoder =
    encoding === "br"
      ? createBrotliCompress({
          flush: constants.BROTLI_OPERATION_FLUSH,
          params: { [constants.BROTLI_PARAM_QUALITY]: 4 },
        })
      : createGzip({ flush: constants.Z_SYNC_FLUSH });
  const source = Readable.fromWeb(body as unknown as NodeReadableStream);
  // A page that fails or a reader who leaves ends the other side as well.
  source.on("error", (error) => encoder.destroy(error));
  encoder.on("close", () => source.destroy());
  return new Response(
    Readable.toWeb(source.pipe(encoder)) as unknown as ReadableStream,
    init,
  );
}

export default defineMiddleware(async (event, next) => {
  const response = await next();
  return response instanceof Response
    ? compressed(event.req, response)
    : response;
});
