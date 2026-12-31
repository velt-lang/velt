// The book's page: sent at once, its reviews 300 ms later in the same answer. Both orders: the
// script before the reviews, and the reviews before the script. usage: node late.mjs <url>
import { createRequire } from "node:module";
import assert from "node:assert/strict";
const { chromium } = createRequire(import.meta.url)("playwright");
const url = process.argv[2];

const t0 = performance.now();
const answer = await fetch(`${url}/books/2`);
let first = 0, html = "";
for await (const chunk of answer.body) {
  first ||= performance.now() - t0;
  html += Buffer.from(chunk).toString();
}
const all = performance.now() - t0;
assert.ok(first < 150 && all > 290, `${first} ${all}`);
console.log(`the page came after ${first.toFixed(0)} ms, its end after ${all.toFixed(0)} ms`);

const browser = await chromium.launch();
for (const scriptLate of [false, true]) {
  const page = await browser.newPage();
  page.setDefaultTimeout(8000);
  const said = [], asked = [];
  page.on("console", (m) => said.push(m.text()));
  page.on("pageerror", (e) => said.push(String(e)));
  page.on("request", (r) => asked.push(new URL(r.url()).pathname));
  if (scriptLate) await page.route("**/browser.js", async (r) => { await new Promise((d) => setTimeout(d, 600)); await r.continue(); });
  await page.goto(`${url}/books/2`, { waitUntil: "commit" });
  await page.waitForSelector(".loading");
  await page.evaluate(() => {
    document.querySelector(".card").marked = true;
    new MutationObserver(() => { const r = document.querySelector(".reviews"); if (r) r.marked ??= "server"; }).observe(document.querySelector("#app"), { childList: true, subtree: true });
  });
  await page.waitForSelector(".reviews li:nth-child(2)");
  if (scriptLate) await page.waitForResponse("**/browser.js");
  await page.waitForTimeout(100);
  assert.equal(await page.locator(".loading").count(), 0);
  assert.deepEqual(await page.evaluate(() => [document.querySelector(".card").marked, document.querySelector(".reviews").marked, document.querySelectorAll("template").length]), [true, "server", 0]);
  assert.match(await page.locator(".reviews").textContent(), /Better than <the film>/);
  assert.deepEqual(asked, ["/books/2", "/browser.js"]);
  // Alive: a link changes the page without loading it.
  await page.click("text=All books");
  await page.waitForSelector(".books .book:nth-child(4)");
  assert.deepEqual(asked.slice(2), ["/api/books"]);
  assert.equal(new URL(page.url()).pathname, "/books");
  await page.goBack();
  await page.waitForSelector(".reviews li:nth-child(2)");
  assert.deepEqual(said, []);
  console.log(`${scriptLate ? "reviews before the script" : "script before the reviews"}: the server's nodes stay, nothing asked for again, links work`);
  await page.close();
}
await browser.close();
