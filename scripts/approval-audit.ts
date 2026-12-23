/**
 * PW=/path/to/playwright bun --no-env-file scripts/approval-audit.ts [output directory] [glass|classic]
 * Uses only the video demo's throwaway Postgres database and local app.
 */
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { SQL } from "bun";
import { bearer, type Client, op, signIn } from "./video/lib/api";
import { launchDemoBrowser } from "./video/lib/playwright";
import { ensureDevServer } from "./video/lib/server";

const dir = process.argv[2] ?? "/tmp/zack-approval-audit";
const design = process.argv[3] ?? "glass";
assert(["glass", "classic"].includes(design), design);
const srv = await ensureDevServer();
try {
  const { baseUrl, otp } = srv;
  const mara = await signIn(baseUrl, "mara@example.test", otp);
  const jonas = await signIn(baseUrl, "jonas@example.test", otp);
  async function agent(owner: Client, actor: string) {
    const { token } = await op(owner, "token.create", {
      name: "approval-e2e",
      actor,
    });
    const client = bearer(baseUrl, token);
    await op(client, "me"); // Register as an online handoff target.
    return client;
  }
  const ops = await agent(mara, "ops-mara");
  const build = await agent(jonas, "codex-jonas");
  const deadline = () => new Date(Date.now() + 3600000).toISOString();
  const handoff = () =>
    op(build, "request.handoff", {
      need: "Bitte das Protokoll des letzten Staging-Imports prüfen und den Fehler an den Auftrag hängen.",
      why: "Dem Server fehlt der lokale Zugriff.",
      done: "Protokoll geprüft und Rückmeldung am Auftrag.",
      form: "text",
      target: "ops-mara",
      deadline: deadline(),
    });
  const keys = () =>
    op(ops, "key.request", {
      name: "farnquadrat-staging",
      reason: "Lichttest für Flimmerhut einmalig auf Staging gegenprüfen.",
      minutes: 30,
    });
  const get = async (id: string) =>
    (await op(mara, "request.list", { id })).requests[0];
  const row = await handoff();
  const batch = await keys();
  const id = batch.items[0].reviewId;
  assert((await get(id)).asksYou && (await get(row.id)).asksYou);
  const browser = await launchDemoBrowser();
  try {
    const errors: string[] = [];
    async function screen(width: number, height: number, look: string) {
      const context = await browser.newContext({
        viewport: { width, height },
        isMobile: width < 600,
        hasTouch: width < 600,
        locale: "de-DE",
        reducedMotion: "reduce",
      });
      await context.addCookies(
        mara.headers.cookie.split("; ").map((pair) => ({
          name: pair.split("=")[0],
          value: pair.slice(pair.indexOf("=") + 1),
          url: baseUrl,
        })),
      );
      await context.addCookies([
        {
          name: "zack_view",
          value: encodeURIComponent(JSON.stringify({ design, look })),
          url: baseUrl,
        },
      ]);
      const p = await context.newPage();
      p.setDefaultTimeout(10000);
      p.on("pageerror", (e: Error) => errors.push(e.message));
      const button = (name: RegExp) => p.getByRole("button", { name }).first();
      const open = async (path: string, label: RegExp) => {
        const listening = p.waitForRequest("**/api/v1/stream", {
          timeout: 60000,
        });
        await p.goto(baseUrl + path, {
          waitUntil: "domcontentloaded",
          timeout: 60000,
        });
        await listening;
        await button(label).waitFor();
        await p.evaluate(() => document.fonts.ready);
      };
      const shot = async (name: string) => {
        await p.screenshot({
          path: join(dir, `${name}-${width}-${look}.png`),
          animations: "disabled",
        });
        assert(
          await p.evaluate(
            () => document.documentElement.scrollWidth <= innerWidth,
          ),
          "horizontal overflow",
        );
      };
      const visible = async (label: RegExp) => {
        const result = await button(label).evaluate((b: HTMLButtonElement) => {
          const { top, bottom, left, right } = b.getBoundingClientRect();
          const x = (left + right) / 2;
          return (
            [top + 3, bottom - 3].every((y) =>
              b.contains(document.elementFromPoint(x, y)),
            ) && b.scrollWidth <= b.clientWidth + 1
          );
        });
        assert(result, `${look} ${width} obscured decision ${label}`);
      };
      return { p, context, button, open, shot, visible };
    }
    for (const [w, h, look] of [
      [390, 844, "light"],
      [1440, 900, "dark"],
      [320, 640, "dark"],
      [390, 844, "dark"],
      [1440, 900, "light"],
    ] as const) {
      const { context, p, button, open, shot, visible } = await screen(
        w,
        h,
        look,
      );
      await open(`/inbox?r=${id}`, /Alle freigeben/);
      await p
        .getByText("2 Karten warten auf dich", { exact: true })
        .first()
        .waitFor();
      await shot("keys");
      if (w === 320) {
        const last = p
          .getByRole("checkbox", { name: "CUE_TEST_TOKEN" })
          .first();
        await last.scrollIntoViewIfNeeded();
        await last.click({ trial: true });
        await shot("keys-scroll");
      }
      await visible(/Alle freigeben/);
      await visible(/Ablehnen/);
      await open(`/inbox?r=${row.id}`, /Freigeben/);
      await shot("handoff");
      await visible(/Freigeben/);
      await visible(/Ablehnen/);
      await open("/schluessel", /Alle freigeben/);
      await shot("collection");
      // On the smallest phone the card starts below the page's own title.
      if (w === 320)
        await button(/Ablehnen/).evaluate((b: HTMLButtonElement) =>
          b.scrollIntoView({ block: "nearest", behavior: "instant" }),
        );
      await visible(/Alle freigeben/);
      await visible(/Ablehnen/);
      await context.close();
      console.log("Layout OK", w, look);
    }

    const { p, context, open, button, shot } = await screen(390, 844, "light");
    const decision = "**/api/v1/op/request.answer";
    const submit = async (label: RegExp, name = "request.answer") => {
      const [response] = await Promise.all([
        p.waitForResponse((response: { url: () => string }) =>
          response.url().endsWith(`/op/${name}`),
        ),
        button(label).click(),
      ]);
      assert((await response.json()).ok, `failed ${name}`);
    };
    await open("/inbox", /Alle freigeben|Freigeben/);
    await button(design === "classic" ? /^Liste$/ : /^1 von \d+$/).click();
    const list = p.getByRole("list", { name: "Karten" });
    await list.getByText(/STAGING_API_KEY/).waitFor();
    const rows = await list.getByRole("listitem").allTextContents();
    assert.equal(rows.length, 2);
    assert(
      rows[0].includes("Staging-Imports"),
      "earlier handoff deadline first",
    );
    await shot("list");
    await button(/^Stapel$/).click();
    await open(`/inbox?r=${row.id}`, /Freigeben/);
    await submit(/Freigeben/, "request.decide");
    assert.equal((await get(row.id)).asksYou, false);
    await op(ops, "request.deliver", {
      id: row.id,
      result: "Zeile 4812 hat keine Szenen-ID.",
      evidence: "Testlog Zeile 4812",
    });
    assert.equal(
      (await op(build, "request.wait", { id: row.id, seconds: 0 })).state,
      "answered",
    );
    console.log("Handoff OK");
    const read = "**/api/v1/op/request.list";
    await p.route(read, (route: { abort: () => Promise<void> }) =>
      route.abort(),
    );
    await open("/schluessel", /Erneut laden/);
    await shot("read-error");
    await p.unroute(read);
    await button(/Erneut laden/).click();
    await button(/Alle freigeben/).waitFor();
    const option = p.getByRole("checkbox", { name: "CUE_TEST_TOKEN" }).first();
    await option.uncheck();
    await button(/1 von 2 freigeben/).waitFor();
    await shot("partial");
    // A failed answer must restore exactly the same selection and allow retry.
    await p.route(
      decision,
      (route: { abort: () => Promise<void> }) => route.abort(),
      { times: 1 },
    );
    await Promise.all([
      p.waitForEvent("requestfailed", {
        predicate: (r: { url: () => string }) =>
          r.url().endsWith("/op/request.answer"),
      }),
      button(/1 von 2 freigeben/).click(),
    ]);
    await p
      .locator("[aria-busy=false]")
      .filter({ has: option })
      .first()
      .waitFor();
    assert.equal(await option.isChecked(), false);
    assert((await get(id)).asksYou);
    await submit(/1 von 2 freigeben/);
    await p.locator("#waiting-keys").waitFor({ state: "detached" });
    const status = await op(ops, "key.status", { id: batch.id });
    assert.deepEqual(status.approved, ["farnquadrat-staging/STAGING_API_KEY"]);
    assert.equal(status.pending.length, 0);
    console.log("Partial approval and retry OK");

    const second = await keys();
    const next = second.items[0].reviewId;
    assert(next);
    await open(`/inbox?r=${id}`, /Zurück zum Stapel/);
    await p
      .locator("[data-inbox] [role=status]")
      .filter({ hasText: "1 Karte wartet auf dich" })
      .first()
      .waitFor();
    await p.keyboard.press("1");
    await p.getByRole("checkbox", { name: "CUE_TEST_TOKEN" }).first().waitFor();
    assert((await get(next)).asksYou);
    for (const name of ["CUE_TEST_TOKEN", "STAGING_API_KEY"]) {
      await p.getByRole("checkbox", { name }).first().uncheck();
    }
    assert(await button(/^Freigeben/).isDisabled());
    await p.keyboard.press("1");
    assert((await get(next)).asksYou);
    await submit(/^Ablehnen/);
    assert.equal((await get(next)).status, "rejected");
    console.log("Settled link and rejection OK");

    await op(mara, "agent.action-policy", {
      agent: "ops-mara",
      actionKind: "other",
      mode: "approval",
    });
    const request = (target: string) =>
      op(ops, "request.approval", {
        payload: {
          kind: "other",
          target,
          values: [{ name: "stage", value: "test" }],
        },
        deadline: deadline(),
      });
    const first = await request("Staging freigeben");
    const other = await request("Zweiten Auftrag starten");
    await open(`/inbox?r=${first.id}`, /^Freigeben/);
    await shot("decision");
    await submit(/^Freigeben/);
    assert.equal((await get(first.id)).verdict, "yes");
    await open(`/inbox?r=${other.id}`, /^Nein/);
    await submit(/^Nein/);
    assert.equal((await get(other.id)).verdict, "no");
    const withdrawn = await keys();
    await open(`/inbox?r=${withdrawn.items[0].reviewId}`, /Alle freigeben/);
    await op(ops, "request.stop", {
      id: withdrawn.id,
      reason: "Schon erledigt.",
    });
    await button(/Zurück zum Stapel/).waitFor();
    assert.equal(
      await p.getByRole("button", { name: /Alle freigeben/ }).count(),
      0,
    );
    await p
      .locator("[data-inbox] [role=status]")
      .filter({ hasText: "0 Karten warten auf dich" })
      .first()
      .waitFor();
    await p
      .getByText(/Zurückgezogen von @ops-mara/)
      .first()
      .waitFor();
    assert.equal(await p.getByText(/Übergabe gestoppt/).count(), 0);
    await shot("withdrawn");
    console.log("Approve, reject and live withdrawal OK");

    const secret = await op(ops, "request.handoff", {
      need: "Testzugang zum Probepult",
      why: "Lokaler Test",
      done: "Testzugang hinterlegt",
      form: "credential",
      capability: "test-stage",
      deadline: deadline(),
    });
    // Advance the unmatched handoff to the normal escalation sweep.
    const sql = new SQL(srv.databaseUrl);
    try {
      await sql`update request set created_at=now()-interval '11 minutes' where id=${secret.id}`;
    } finally {
      await sql.close();
    }
    await op(mara, "sweep");
    await open(`/inbox?r=${secret.id}`, /Zugangsdaten übergeben/);
    const input = p.locator('input[type="password"]').first();
    await input.fill("synthetic-demo-only");
    await input.press("Escape");
    assert.equal(await p.locator('input[type="password"]').count(), 0);
    await button(/Zugangsdaten übergeben/).click();
    assert.equal(await input.inputValue(), "");
    await shot("private");
    await input.fill("synthetic-demo-only");
    await submit(/Zugangsdaten übergeben/);
    assert.equal((await get(secret.id)).state, "answered");
    assert(
      !JSON.stringify(await get(secret.id)).includes("synthetic-demo-only"),
    );
    console.log("Private reply OK");
    await open(`/inbox?r=${randomUUID()}`, /Zurück zum Stapel/);
    assert(
      !/vor \d+ Jahren/.test(await p.locator("[data-inbox]").textContent()),
    );
    await context.close();
    assert.deepEqual(errors, []);
    console.log("OK", design, dir);
  } finally {
    await browser.close();
  }
} finally {
  await srv.stop();
}
