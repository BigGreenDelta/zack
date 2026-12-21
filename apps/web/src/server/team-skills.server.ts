import { postOp } from "./http.server";

const skillFile =
  /^([a-z0-9][a-z0-9-]{0,79})\/(SKILL|references\/[a-z0-9][a-z0-9-]{0,79})\.md$/;

export async function teamSkill(request: Request, path: string) {
  const manifest = path === "manifest.json";
  const match = skillFile.exec(path);
  if (!manifest && !match) return new Response(null, { status: 404 });
  const name = match
    ? `team/${match[1]}${match[2] === "SKILL" ? "" : `/${match[2]}`}`
    : "team/manifest.json";

  // Use the REST dispatcher in-process for session, bearer, scope and Wiki checks.
  const headers = new Headers(request.headers);
  headers.set("content-type", "application/json");
  const response = await postOp(
    new Request(request.url, {
      method: "POST",
      headers,
      signal: request.signal,
      body: JSON.stringify({ name }),
    }),
    "docs.get",
  );
  if (!response.ok) return response;
  const { data } = await response.json();
  return new Response(data.markdown, {
    headers: {
      "content-type": manifest
        ? "application/json"
        : "text/markdown; charset=utf-8",
      "cache-control": "private, no-store",
      "x-content-type-options": "nosniff",
    },
  });
}
