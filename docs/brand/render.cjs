// Captures the raster brand assets from render.html and robots.html.
// Usage: PW=/path/to/node_modules/playwright node docs/brand/render.cjs
const { chromium } = require(process.env.PW);
const path = require('path');
const R = path.join(__dirname, '../..');
const jobs = [
  ['#wordmark', 'docs/brand/wordmark-chrome.png', 2, true],
  ['#wordmark-small', 'docs/brand/wordmark-chrome-small.png', 2, true],
  ['#icon-1024', 'docs/brand/app-icon-1024.png', 1, true],
  ['#icon-512', 'apps/web/public/icons/icon-512.png', 1, true],
  ['#icon-192', 'apps/web/public/icons/icon-192.png', 1, true],
  ['#maskable-512', 'apps/web/public/icons/icon-maskable-512.png', 1, false],
  ['#apple-180', 'apps/web/public/icons/apple-touch-icon.png', 1, false],
  ['#og', 'apps/web/public/og.png', 1, false],
];
(async () => {
  const browser = await chromium.launch({ channel: process.env.PW_CHANNEL });
  for (const scale of process.argv.includes('--robots') ? [] : [1, 2]) {
    const ctx = await browser.newContext({ viewport: { width: 1800, height: 1400 }, deviceScaleFactor: scale });
    const page = await ctx.newPage();
    await page.goto('file://' + path.join(R, 'docs/brand/render.html'));
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(600);
    for (const [sel, out, s, clear] of jobs) {
      if (s !== scale) continue;
      await page.locator(sel).screenshot({ path: path.join(R, out), omitBackground: clear });
      console.log('✓', out);
    }
    await ctx.close();
  }
  const art = await browser.newPage({ viewport: { width: 1800, height: 1300 } });
  await art.goto('file://' + path.join(__dirname, 'robots.html'));
  await art.waitForFunction(() => document.title === 'Ready');
  for (const [id, file] of [['banner', 'banner.png'], ['share', 'social-preview.png']]) {
    await art.locator('#' + id).screenshot({ path: path.join(__dirname, file), omitBackground: true });
  }
  await browser.close();
})();
