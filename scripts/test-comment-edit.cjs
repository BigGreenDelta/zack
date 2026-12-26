const assert = require("node:assert/strict");
const { chromium } = require(process.env.PW ?? "playwright");

async function main() {
  const origin = process.env.BETTER_AUTH_URL || "http://localhost:4310";
  assert.match(new URL(origin).hostname, /^(localhost|127\.0\.0\.1)$/);
  const email = process.env.ZACK_SMOKE_EMAIL || "toni@example.test";
  const otp = process.env.ZACK_DEV_OTP;
  assert.ok(otp, "Set the local server's ZACK_DEV_OTP.");
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ locale: "en-GB" });
    const post = async (path, data) => {
      const response = await page.request.post(origin + path, {
        headers: { origin },
        data,
      });
      assert.ok(response.ok(), path);
      return (await response.json()).data;
    };
    await post("/api/auth/email-otp/send-verification-otp", {
      email,
      type: "sign-in",
    });
    await post("/api/auth/sign-in/email-otp", { email, otp });
    const op = (name, data) => post(`/api/v1/op/${name}`, data);
    const { num: id, status } = await op("task.create", {
      title: `Meeting ${Date.now()}`,
    });
    const comment = await op("comment.add", { id, text: "Monday" });
    const download = Promise.withResolvers();
    await page.route("**/CommentEditor*.{js,tsx}*", async (route) => {
      await download.promise;
      await route.continue();
    });
    await page.goto(`${origin}/inbox?t=${id}`, {
      waitUntil: "domcontentloaded",
    });
    const thread = page.locator("section[aria-labelledby=comments-heading]");
    const button = (name) => page.getByRole("button", { name, exact: true });
    const edit = thread.locator(".tiptap");
    const composer = page.locator("#task-composer");
    const keepTyping = async (box, text) => {
      await page.locator(".tiptap:focus").waitFor();
      assert.ok(await box.evaluate((el) => el === document.activeElement));
      await page.keyboard.type(" and bring notes");
      assert.equal(await box.textContent(), `${text} and bring notes`);
    };
    const start = thread.getByRole("button", { name: "Edit", exact: true });
    await start.click();
    await page.keyboard.type("see");
    assert.ok(await thread.locator("textarea:focus").count());
    const title = page.locator("textarea[data-own-size]").last();
    await title.click();
    download.resolve();
    await edit.waitFor();
    assert.equal((await op("task.get", { id })).status, status);
    assert.ok(await title.evaluate((el) => el === document.activeElement));
    await button("Cancel").click();

    await start.click();
    await edit.waitFor();
    assert.ok(await edit.evaluate((el) => el === document.activeElement));
    const startShortcut = async (target, enabled) => {
      await target.focus();
      await page.waitForTimeout(500); // Outlast the typing guard.
      const handled = await target.evaluate((el) => {
        if (document.activeElement !== el) throw Error("Lost focus");
        return !el.dispatchEvent(
          new KeyboardEvent("keydown", {
            key: "s",
            code: "KeyS",
            bubbles: true,
            cancelable: true,
          }),
        );
      });
      assert.equal(handled, enabled);
    };
    await startShortcut(button("Cancel"), false);
    await edit.focus();
    await page.keyboard.type(" at noon");
    page.once("dialog", (dialog) => dialog.dismiss());
    await button("Cancel").click();
    await keepTyping(edit, "Monday at noon");
    await edit.fill("Monday at noon");
    await page.keyboard.press("Control+End");
    await page.route("**/comment.edit", (route) => route.abort(), { times: 1 });
    await button("Save").click();
    await thread.getByRole("alert").waitFor();
    await keepTyping(edit, "Monday at noon");

    await op("comment.edit", {
      id: comment.id,
      replaces: comment.body,
      editedAt: null,
      text: "Tuesday",
    });
    await page.keyboard.press("Control+Enter");
    await thread.getByRole("alert").filter({ hasText: "Tuesday" }).waitFor();
    await keepTyping(edit, "Monday at noon and bring notes");

    await composer.fill("New reply");
    await page.route("**/comment.add", (route) => route.abort(), { times: 1 });
    await button("Send").click();
    await page.locator("p[role=alert]").waitFor();
    await keepTyping(composer, "New reply");

    const stay = button("Stay and keep the text");
    for (const name of ["Cancel", "Save"]) {
      await button(name).focus();
      await page.keyboard.press("Escape");
      await stay.click();
      assert.match(await edit.textContent(), /Monday at noon/);
    }
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "Close", exact: true })
      .first()
      .click();
    await stay.click();
    assert.match(await composer.textContent(), /New reply/);

    await op("comment.add", { id, text: "Another note\n\n".repeat(18) });
    await op("comment.delete", { id: comment.id });
    await thread.getByText(/no longer in the thread/).waitFor();
    assert.match(await edit.textContent(), /Monday at noon/);
    const other = thread.getByRole("button", { name: "Edit", exact: true });
    page.once("dialog", (dialog) => dialog.accept());
    await other.click();
    assert.ok(await edit.evaluate((el) => el.scrollTop > 0));
    await edit.fill("Updated note");
    await button("Save").click();
    await thread.getByText("Updated note", { exact: true }).waitFor();
    await thread.locator("button:focus").waitFor();
    assert.ok(await other.evaluate((el) => el === document.activeElement));

    // Finish each request only once the person has started typing elsewhere.
    await other.click();
    await edit.fill("Final note");
    for (const fail of [true, false]) {
      await page.route(
        "**/comment.edit",
        async (route) => {
          // The disabled editor has lost focus and the typing guard expires.
          await page.waitForTimeout(500);
          await page.keyboard.type("see");
          await composer.fill("My reply");
          if (fail) await route.abort();
          else await route.continue();
        },
        { times: 1 },
      );
      await button("Save").click();
      if (fail) await thread.getByRole("alert").waitFor();
      else await thread.getByText("Final note", { exact: true }).waitFor();
      await keepTyping(composer, "My reply");
      assert.equal((await op("task.get", { id })).status, status);
    }

    await page.route("**/comment.add", async (route) => {
      await other.click();
      await edit.fill("Another edit");
      await route.abort();
    });
    await button("Send").click();
    await page.locator("p[role=alert]").waitFor();
    await keepTyping(edit, "Another edit");
    assert.equal(await composer.textContent(), "My reply and bring notes");

    const typeAfterClose = async (box) => {
      await page.waitForTimeout(500);
      await page.keyboard.type("see");
      assert.match(await box.textContent(), /see/);
      assert.equal((await op("task.get", { id })).status, status);
    };
    const insert = thread.getByRole("button", { name: "Insert block" });
    await insert.click();
    await page.getByRole("menu").waitFor();
    await page.keyboard.press("Escape");
    await typeAfterClose(edit);

    await edit.fill("Meeting");
    await insert.click();
    const picker = page.waitForEvent("filechooser");
    await page.getByRole("menuitem", { name: "Image or file" }).click();
    await (await picker).setFiles([]);
    await typeAfterClose(edit);

    for (const box of [edit, composer]) {
      for (const [key, url] of [
        ["Enter", "https://example.org"],
        ["Escape", "https://example.org"],
        ["Enter", ""],
      ]) {
        await box.fill("Meeting on Monday");
        await page.keyboard.press("Control+End");
        await page.keyboard.press("Control+Shift+ArrowLeft");
        await page.keyboard.press("Control+k");
        const address = page.getByLabel("Link address or page");
        await address.fill(url);
        await address.press(key);
        await address.waitFor({ state: "hidden" });
        await typeAfterClose(box);
      }
    }

    // Hold the upload until the reply has focus, then finish typing there.
    await page.route(
      "**/files",
      async (route) => {
        await composer.fill("My reply");
        await route.continue();
      },
      { times: 1 },
    );
    await edit.click();
    await edit.evaluate((el) => {
      const data = new DataTransfer();
      data.items.add(new File(["Notes"], "notes.txt", { type: "text/plain" }));
      el.dispatchEvent(
        new ClipboardEvent("paste", {
          clipboardData: data,
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    await edit.getByText("notes.txt").waitFor();
    await page.waitForTimeout(500);
    await keepTyping(composer, "My reply");

    const viewport = page.viewportSize();
    for (const width of [viewport.width, 320]) {
      await page.setViewportSize({ width, height: 880 });
      await edit.fill("");
      await edit.evaluate((el) => {
        const data = new DataTransfer();
        data.setData("text/plain", "See [notes](https://example.org) x");
        el.dispatchEvent(
          new ClipboardEvent("paste", {
            clipboardData: data,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
      await edit.locator("a").click();
      const remove = page.locator(".glass-float").getByRole("button", {
        name: "Remove",
        exact: true,
      });
      await remove.waitFor();
      const rect = await remove.boundingBox();
      assert.ok(rect.x >= 0 && rect.x + rect.width <= width);
      await remove.click();
      await edit.locator("a").waitFor({ state: "detached" });
      assert.equal(await edit.textContent(), "See notes x");
    }
    await page.setViewportSize(viewport);
    page.once("dialog", (dialog) => dialog.accept());
    await button("Cancel").click();
    await edit.waitFor({ state: "detached" });
    const panel = page.getByRole("dialog");
    await startShortcut(panel, false);
    assert.equal((await op("task.get", { id })).status, status);
    await composer.fill("");
    await startShortcut(panel, true);
  } finally {
    await browser.close();
  }
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
