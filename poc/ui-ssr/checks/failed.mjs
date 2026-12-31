// Reviews that can't be loaded: the page stays, says so, and a second try from the browser works.
import { createRequire } from "node:module";
import assert from "node:assert/strict";
const { chromium } = createRequire(import.meta.url)("playwright");
const url = process.argv[2];
const html = await (await fetch(`${url}/books/3`)).text();
assert.match(html, /could not be loaded/);
assert.ok(html.includes("The Dispossessed") && !html.includes("not to be had"), "the reason stays on the server");
const browser = await chromium.launch();
for (const scriptLate of [false, true]) {
  const page = await browser.newPage();
  page.setDefaultTimeout(8000);
  const said = [], asked = [];
  page.on("console", (m) => said.push(m.text()));
  page.on("pageerror", (e) => said.push(String(e)));
  page.on("request", (r) => asked.push(new URL(r.url()).pathname));
  if (scriptLate) await page.route("**/browser.js", async (r) => { await new Promise((d) => setTimeout(d, 600)); await r.continue(); });
  await page.goto(`${url}/books/3`);
  await page.waitForSelector(".error button");
  await page.waitForTimeout(150);
  assert.deepEqual(asked, ["/books/3", "/browser.js"]);
  await page.click(".error button");
  await page.waitForSelector(".reviews li:nth-child(2)");
  assert.equal(await page.locator(".error").count(), 0);
  assert.deepEqual(said, []);
  await page.close();
}
await browser.close();
console.log("failed load: the page stays and says so, and trying again shows the reviews");
