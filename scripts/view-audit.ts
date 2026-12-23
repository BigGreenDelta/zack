/**
 * PW=/path/to/playwright bun --no-env-file scripts/view-audit.ts [output directory] [desk|phone]
 * "Ansicht anpassen" in a real browser: both designs, light and dark, desk
 * and phone; every choice live, kept over a reload and drawn by the server;
 * nothing in the console. Uses only the video demo's throwaway database.
 */
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { accents, densities, designs } from "../packages/core/src/view";
import { bearer, op, signIn } from "./video/lib/api";
import { launchDemoBrowser } from "./video/lib/playwright";
import { ensureDevServer } from "./video/lib/server";

const dir = process.argv[2] ?? "/tmp/zack-view-audit";
const sizes = (["desk", "phone"] as const).filter(
  (size) => !process.argv[3] || size === process.argv[3],
);
mkdirSync(dir, { recursive: true });
/** What a plain page is made of, and everything on it that still shines. */
const flat = (p: { evaluate: <T>(run: () => T) => Promise<T> }) =>
  p.evaluate(() => {
    const page =
      document.getElementById("main")?.parentElement?.parentElement ??
      document.body;
    let ground = getComputedStyle(document.body).backgroundColor;
    for (
      let element: Element | null = page;
      element && element !== document.body;
      element = element.parentElement
    ) {
      const { backgroundColor } = getComputedStyle(element);
      if (!/^rgba\(.*, 0\)$|transparent/.test(backgroundColor)) {
        ground = backgroundColor;
        break;
      }
    }
    const shining = [...document.querySelectorAll("body *")]
      .filter((element) => element.getClientRects().length)
      .filter((element) => {
        const style = getComputedStyle(element);
        return (
          (style.backdropFilter && style.backdropFilter !== "none") ||
          /chrome|metal|backdrop|feTurbulence/.test(style.backgroundImage)
        );
      })
      .map((element) => element.className.toString().slice(0, 80));
    return { ground, shining };
  });

const srv = await ensureDevServer();
try {
  const { baseUrl, otp } = srv;
  const mara = await signIn(baseUrl, "mara@example.test", otp);
  const { token } = await op(mara, "token.create", {
    name: "view-e2e",
    actor: "ops-mara",
  });
  // Something has to wait, or there is no question to show or hide.
  const { id: request } = await op(bearer(baseUrl, token), "request.ask", {
    question: "Sollen Belege per E-Mail oder per Foto ankommen?",
    options: ["Per Foto", "Per E-Mail"],
    recommended: "Per Foto",
    blocker: "Ohne Antwort steht der Eingang still.",
    activity: "Ich baue solange die Ablage.",
    reason: "Beide Wege brauchen eigene Texte.",
    fallback: "Es bleibt beim Foto.",
    deadline: new Date(Date.now() + 3600000).toISOString(),
  });
  const browser = await launchDemoBrowser();
  const errors: string[] = [];
  let at = "";

  /** A device with nothing kept yet. */
  async function device(size: "desk" | "phone", device: "light" | "dark") {
    const phone = size === "phone";
    const context = await browser.newContext({
      viewport: phone
        ? { width: 390, height: 844 }
        : { width: 1440, height: 900 },
      isMobile: phone,
      hasTouch: phone,
      locale: "de-DE",
      timezoneId: "Europe/Berlin",
      colorScheme: device,
      reducedMotion: "reduce",
    });
    await context.addCookies(
      mara.headers.cookie.split("; ").map((pair) => ({
        name: pair.split("=")[0],
        value: pair.slice(pair.indexOf("=") + 1),
        url: baseUrl,
      })),
    );
    // Vite covers the page with this when a slow machine drops a request on the way to the next
    // page. Errors of the page itself are collected below.
    await context.addInitScript(() =>
      customElements.define("vite-error-overlay", class extends HTMLElement {}),
    );
    const p = await context.newPage();
    p.setDefaultTimeout(30000);
    p.on("pageerror", (e: Error) => errors.push(`${at}: ${e.message}`));
    p.on("console", (m: { type: () => string; text: () => string }) => {
      if (m.type() === "error" || /hydrat|act\(/i.test(m.text()))
        errors.push(`${at}: ${m.text()}`);
    });
    const root = () =>
      p.evaluate(() => {
        const { design, look, surface, density, accent, slim, desks } =
          document.documentElement.dataset;
        return {
          design,
          look,
          surface,
          density,
          accent: accent ?? "standard",
          slim: slim !== undefined,
          desks: desks !== undefined,
        };
      });
    const go = async (path: string) => {
      await p.goto(baseUrl + path, { waitUntil: "load", timeout: 60000 });
      // On a phone the new design's Inbox is the pile alone: the page is hidden.
      await p.locator("#main").waitFor({ state: "attached" });
      await p.evaluate(() => document.fonts.ready);
      // The panel answers only once the page has been taken over.
      await p.waitForFunction(
        () =>
          Object.keys(document.getElementById("main") ?? {}).some((key) =>
            key.startsWith("__react"),
          ),
        undefined,
        { timeout: 120000 },
      );
    };
    const panel = p.locator('[data-choice="design:glass"]');
    const openPanel = async () => {
      if (await panel.isVisible()) return;
      if (phone && (await root()).design === "classic") {
        await p.getByRole("button", { name: "Mehr" }).click();
        await p.getByRole("button", { name: "Ansicht anpassen" }).click();
      } else await p.locator("[data-view-button]").first().click();
      await panel.waitFor();
    };
    const choose = async (choice: string) => {
      await openPanel();
      await p.locator(`[data-choice="${choice}"]`).click();
    };
    const toggle = async (label: string) => {
      await openPanel();
      await p.locator("label").filter({ hasText: label }).last().click();
    };
    const closePanel = async () => {
      if (!(await panel.isVisible())) return;
      await p.keyboard.press("Escape");
      await panel.waitFor({ state: "detached" });
    };
    const shot = async (name: string) => {
      await p.screenshot({
        path: join(dir, `${name}-${size}-${device}.png`),
        animations: "disabled",
      });
      assert(
        await p.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
        `${at}: horizontal overflow`,
      );
    };
    /** What the server draws before any script has run. */
    const served = async () => {
      const html = await (await context.request.get(`${baseUrl}/`)).text();
      return html.slice(html.indexOf("<html"), html.indexOf("<head"));
    };
    return {
      p,
      context,
      go,
      root,
      choose,
      toggle,
      openPanel,
      closePanel,
      shot,
      served,
    };
  }

  try {
    for (const size of sizes)
      for (const look of ["dark", "light"] as const) {
        const d = await device(size, look);
        const { p, root } = d;
        const phone = size === "phone";
        at = `${size} ${look}`;
        await d.go("/");
        assert.deepEqual(await root(), {
          design: "glass",
          look,
          surface: "glass",
          density: "standard",
          accent: "standard",
          slim: false,
          desks: true,
        });

        // The page keeps its state while the design around it changes.
        await p.evaluate(() => {
          document.getElementById("main")?.setAttribute("data-same", "");
        });
        await d.choose("design:classic");
        await p.locator('html[data-design="classic"]').waitFor();
        assert.equal((await root()).look, look, "the look stays");
        assert.equal((await root()).desks, false, "Classic starts without");
        assert(
          await p.locator("#main[data-same]").count(),
          "the page is still the same element",
        );
        await d.closePanel();
        await p.getByRole("heading", { name: "Heute" }).first().waitFor();
        await d.shot("classic");
        assert.match(await d.served(), /data-design="classic"/);
        await d.go("/");
        assert.equal((await root()).design, "classic", "kept after a reload");

        // Light and dark by hand, in both designs, and back to the device.
        const other = look === "dark" ? "light" : "dark";
        for (const design of designs) {
          await d.choose(`design:${design}`);
          await d.choose(`look:${other}`);
          await p.locator(`html[data-look="${other}"]`).waitFor();
          await d.closePanel();
          await d.shot(`${design}-${other}`);
          await d.go("/");
          assert.equal((await root()).look, other);
          await d.choose("look:auto");
          await p.locator(`html[data-look="${look}"]`).waitFor();
        }
        assert.equal((await root()).design, "classic");
        console.log("Design and look OK", at);

        // Glass or plain, by day and by night, in both designs.
        for (const design of designs) {
          await d.choose(`design:${design}`);
          for (const light of [true, false]) {
            const shown = light ? "light" : "dark";
            at = `${size} ${look} ${design} ${shown}`;
            await d.choose(`look:${shown}`);
            // Nobody chose yet: Classic by day was always plain white.
            assert.equal(
              (await root()).surface,
              design === "classic" && light ? "plain" : "glass",
              at,
            );
            await d.choose("surface:plain");
            await p.locator('html[data-surface="plain"]').waitFor();
            await d.closePanel();
            for (const path of ["/", "/inbox", "/team", "/wiki", "/projekte"]) {
              await d.go(path);
              assert.equal((await root()).surface, "plain", "kept");
              assert.deepEqual(await flat(p), {
                ground: light ? "rgb(255, 255, 255)" : "rgb(0, 0, 0)",
                shining: [],
              });
              if (path === "/" || path === "/inbox")
                await d.shot(
                  `${design}-schlicht-${shown}${path === "/" ? "" : "-inbox"}`,
                );
            }
            await d.go("/");
            assert.match(await d.served(), /data-surface="plain"/);
            await d.choose("surface:glass");
            await p.locator('html[data-surface="glass"]').waitFor();
            await d.closePanel();
            await d.go("/");
            assert.equal((await root()).surface, "glass", "kept");
            assert(
              await p.locator(".backdrop").isVisible(),
              "the lights are on",
            );
            await d.shot(`${design}-glas-${shown}`);
            await d.choose("reset");
            await d.choose(`design:${design}`);
          }
        }
        console.log("Surface OK", size, look);

        for (const design of designs) {
          await d.choose(`design:${design}`);
          at = `${size} ${look} ${design}`;

          // Density: rows really change their height.
          const heights: number[] = [];
          await d.go("/?alle=true");
          for (const density of densities) {
            await d.choose(`density:${density}`);
            await d.closePanel();
            heights.push(
              await p
                .locator("[data-task]")
                .evaluateAll((rows: HTMLElement[]) =>
                  rows
                    .slice(0, 8)
                    .reduce((height, row) => height + row.offsetHeight, 0),
                ),
            );
            if (density !== "standard") await d.shot(`${design}-${density}`);
          }
          assert(
            heights[0] < heights[1] && heights[1] < heights[2],
            `${at}: ${heights}`,
          );
          await d.choose("density:compact");

          for (const accent of accents) {
            await d.choose(`accent:${accent}`);
            assert.equal((await root()).accent, accent);
          }
          await d.choose("accent:copper");

          // Where Zack opens.
          const first = design === "glass" ? "day" : "all";
          await d.choose(`start:${first}`);
          await d.closePanel();
          await d.go("/");
          const day = p.getByRole("heading", { name: "Heute" }).first();
          if (first === "day") await day.waitFor();
          else assert.equal(await day.count(), 0);
          await d.shot(`${design}-start-${first}`);
          const kept = await root();
          assert.equal(kept.density, "compact");
          assert.equal(kept.accent, "copper");

          // The desks, the question and the navigation.
          const desks = p.getByRole("navigation", { name: "Team und Agents" });
          const cards = p.locator("[data-inbox]");
          const before = {
            desks: await desks.count(),
            cards: await cards.count(),
          };
          assert.equal(before.desks, design === "glass" ? 1 : 0);
          assert.equal(before.cards, design === "glass" ? 1 : 0);
          await d.toggle("Männchen am Schreibtisch");
          await d.toggle("Frage, die zuerst kommt");
          await d.toggle("Kompakte Navigation");
          await d.closePanel();
          assert.equal(await desks.count(), 1 - before.desks);
          assert.equal(await cards.count(), 1 - before.cards);
          assert.equal((await root()).slim, true);
          await d.shot(`${design}-other-parts`);
          await d.go("/");
          assert.equal(await desks.count(), 1 - before.desks, "desks kept");
          assert.equal(await cards.count(), 1 - before.cards, "pile kept");
          assert.equal((await root()).slim, true, "navigation kept");

          // Without the pile the question is one click away, and answerable.
          await d.go(`/inbox?r=${request}`);
          await p
            .getByRole("button", { name: /Foto/ })
            .first()
            .click({ trial: true });
          await d.shot(`${design}-inbox`);

          // Every page in this design, with these choices.
          for (const path of [
            "/alle",
            "/wiki",
            "/projekte",
            "/verlauf",
            "/team",
            "/agents",
            "/zeit",
            "/backlog",
            "/pinnwand",
          ]) {
            await d.go(path);
            await d.shot(`${design}${path.replace("/", "-")}`);
          }

          // One click back, and one click back from that.
          await d.go("/");
          await d.choose("reset");
          const fresh = {
            design: "glass",
            look,
            surface: "glass",
            density: "standard",
            accent: "standard",
            slim: false,
            desks: true,
          };
          assert.deepEqual(await root(), fresh);
          await d.closePanel();
          await p
            .getByRole("button", { name: /Rückgängig/ })
            .last()
            .click();
          await p.locator('html[data-accent="copper"]').waitFor();
          assert.equal((await root()).design, design);
          await d.choose("reset");
          await d.closePanel();
          await d.go("/");
          assert.deepEqual(await root(), fresh, "standard after a reload");
          console.log("Choices OK", at);
        }

        if (!phone) {
          // The keyboard: the panel, the narrow navigation, the palette.
          at = `${size} ${look} keys`;
          await p.keyboard.press("Shift+V");
          await p.locator("[data-view-panel]").waitFor();
          await p.keyboard.press("Escape");
          await p.locator("[data-view-panel]").waitFor({ state: "detached" });
          await p.keyboard.press("[");
          await p.locator("html[data-slim]").waitFor();
          await p.keyboard.press("[");
          await p.locator("html:not([data-slim])").waitFor();
          for (const [words, design] of [
            ["Zu Classic wechseln", "classic"],
            ["Zum neuen Design wechseln", "glass"],
          ]) {
            await p.keyboard.press("Control+k");
            await p.keyboard.type(words);
            await p.getByRole("option", { name: words }).first().waitFor();
            await p.keyboard.press("Enter");
            await p.locator(`html[data-design="${design}"]`).waitFor();
            await p.getByRole("dialog").waitFor({ state: "detached" });
          }

          // Nothing typed, open or scrolled is lost by a switch.
          at = `${size} ${look} switch`;
          await d.go(`/inbox?r=${request}`);
          const answer = p
            .locator("[data-inbox] input[type=text]:not([disabled])")
            .first();
          await answer.fill("Beides, bitte");
          for (const design of ["classic", "glass"]) {
            await d.choose(`design:${design}`);
            await p.locator(`html[data-design="${design}"]`).waitFor();
            assert.equal(await answer.inputValue(), "Beides, bitte");
          }
          await answer.fill("");
          await d.go("/?alle=true");
          const scrolled = () =>
            p.evaluate(() => document.getElementById("main")?.scrollTop ?? 0);
          await p.evaluate(() => {
            const main = document.getElementById("main");
            if (main) main.scrollTop = 500;
          });
          for (const design of ["classic", "glass"]) {
            await d.choose(`design:${design}`);
            await p.locator(`html[data-design="${design}"]`).waitFor();
            assert((await scrolled()) > 300, `${at}: ${await scrolled()}`);
          }
          // Two quick presses: the last one holds.
          await d.choose("accent:copper");
          await d.choose("accent:petrol");
          assert.equal((await root()).accent, "petrol");
          await d.choose("reset");
          await d.closePanel();

          // Esc closes this sheet, not the task that is open under it.
          await p.locator("[data-task] [data-row-open]").first().click();
          await p.waitForURL(/[?&]t=\d+/);
          await p.keyboard.press("Shift+V");
          await d.choose("density:airy");
          await p.keyboard.press("Escape");
          await p.locator("[data-view-panel]").waitFor({ state: "detached" });
          assert.match(p.url(), /[?&]t=\d+/, "the task stays open");
          await p.keyboard.press("Escape");
          await p.waitForURL((url: URL) => !url.searchParams.has("t"));

          // Without the pile, a press on whoever waits leads to the question.
          await d.toggle("Frage, die zuerst kommt");
          await d.closePanel();
          await p.locator('[data-seat][data-state="asks"]').first().click();
          await p.waitForURL(/\/inbox/);
          await p.getByText("Sollen Belege per E-Mail").first().waitFor();
          await d.choose("reset");
          await d.closePanel();
          await d.go("/");

          // A second tab follows without a reload.
          at = `${size} ${look} tabs`;
          const second = await d.context.newPage();
          await second.goto(`${baseUrl}/wiki`, { waitUntil: "load" });
          await second.waitForTimeout(1500);
          await d.choose("design:classic");
          await second.locator('html[data-design="classic"]').waitFor();
          await second.close();
          console.log("Keys and tabs OK", at);
        }
        await d.context.close();
      }

    // What a browser kept before there was this panel still holds.
    at = "0.10 look";
    const old = await device("desk", "dark");
    await old.context.addInitScript(() => {
      if (!localStorage.getItem("zack.view"))
        localStorage.setItem("zack.look", "light");
    });
    await old.go("/");
    await old.p.locator('html[data-look="light"]').waitFor();
    assert.equal((await old.root()).look, "light");
    await old.context.close();

    assert.deepEqual(errors, []);
    console.log("OK", dir);
  } finally {
    await browser.close();
  }
} finally {
  await srv.stop();
}
