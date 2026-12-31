// The list page in a real browser: the server's nodes stay, handlers and state work, and nothing
// the page brought is asked for again. usage: node hydrate.mjs <url>
import { createRequire } from "node:module";
import assert from "node:assert/strict";
const { chromium } = createRequire(import.meta.url)("playwright");
const url = process.argv[2];
const browser = await chromium.launch();
const page = await browser.newPage();
const said = [], asked = [];
page.setDefaultTimeout(8000);
process.on("exit", (c) => c && console.log(said, asked));
page.on("console", (m) => said.push(m.text()));
page.on("pageerror", (e) => said.push(String(e)));
page.on("request", (r) => asked.push(`${r.method()} ${new URL(r.url()).pathname}`));

// Hold the script back, mark the server's nodes and type before the page is alive.
let release;
const held = new Promise((r) => (release = r));
await page.route("**/browser.js", async (route) => { await held; await route.continue(); });
await page.goto(`${url}/books`, { waitUntil: "commit" });
await page.waitForSelector(".books .book");
const before = await page.evaluate(() => {
  const all = [...document.querySelectorAll("#app *")];
  all.forEach((n, i) => (n.marked = i));
  window.addEventListener("error", (e) => console.log(e.message));
  return { count: all.length, html: document.querySelector("#app").innerHTML };
});
await page.fill(".filter", "le guin");
release();
await page.waitForFunction(() => document.querySelectorAll(".book").length === 2);
console.log("typed before the script came: the filter works with it, 2 of 4 books");
await page.fill(".filter", "");
await page.waitForFunction(() => document.querySelectorAll(".book").length === 4);
const kept = await page.evaluate(() => [...document.querySelectorAll("#app *")].filter((n) => "marked" in n).length);
console.log(`${kept} of the server's ${before.count} elements are still there (the 2 filtered rows were made anew)`);
assert.equal(kept, before.count - 2 * 4);
assert.equal(await page.evaluate(() => document.querySelector("#app").innerHTML), before.html);
await page.locator(".like").nth(1).click();
await page.locator(".like").nth(1).click();
await page.waitForFunction(() => document.querySelector(".liked").textContent === "Likes this visit: 2");
assert.match(await page.locator(".like").nth(1).textContent(), /♥ [1-9]/);
console.log("a like shows in its row and in the header (the shared store)");
assert.deepEqual(asked.filter((a) => a.includes("/api/")), ["POST /api/books/2/like", "POST /api/books/2/like"]);
console.log("the only calls were the two likes");
assert.deepEqual(said, []);
await page.screenshot({ path: new URL("../out/list.png", import.meta.url).pathname });
await browser.close();
