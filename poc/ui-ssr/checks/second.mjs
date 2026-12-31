// The second app (b/second): slots, state changed in place, every kind of input, a dialog in a portal, scopes for errors.
import { createRequire } from "node:module";
import assert from "node:assert/strict";
const { chromium } = createRequire(import.meta.url)("playwright");
const base = process.argv[2];
const browser = await chromium.launch();
const said = [];

/** Opens `path`; `early` runs on the server's page, before the script is there. The nodes and the HTML must be kept. */
async function open(path, early) {
  const page = await browser.newPage();
  page.setDefaultTimeout(4000);
  page.on("console", (m) => said.push(m.text()));
  page.on("pageerror", (e) => said.push(String(e)));
  await page.addInitScript(() => {
    // `maps`: how often the app walks an array of a followed object, which each render does once.
    const map = Array.prototype.map, Plain = Proxy, followed = new WeakSet();
    window.maps = 0;
    window.Proxy = function (it, how) { const p = new Plain(it, how); followed.add(p); return p; };
    Array.prototype.map = function (...a) { if (followed.has(this)) window.maps++; return map.apply(this, a); };
  });
  let go;
  const wait = new Promise((r) => (go = r));
  await page.route("**/browser.js", async (r) => { await wait; await r.continue(); });
  await page.goto(base + path, { waitUntil: "commit" });
  await page.waitForFunction(() => document.querySelector("#app > :last-child") && window.__ui);
  await page.evaluate(() => { window.nodes = [...document.querySelectorAll("#app *")]; window.html = document.getElementById("app").innerHTML; });
  await early?.(page);
  const loaded = page.waitForEvent("load");
  go();
  await loaded;
  await page.waitForTimeout(50);
  const [same, html, now] = await page.evaluate(() => {
    const all = [...document.querySelectorAll("#app *")];
    return [all.length === nodes.length && all.every((n, i) => n === nodes[i]), html, document.getElementById("app").innerHTML];
  });
  if (!early) {
    assert.ok(same, `${path}: other nodes after hydration`);
    assert.equal(now, html.replace(/<!--\/?!-->/g, ""));
  }
  return page;
}
const text = (page, s) => page.locator(s).allTextContents();
const checks = {
  async slots() {
    const p = await open("/slots");
    await p.click("#add");
    assert.deepEqual(await text(p, ".person"), ["1. Ada *", "2. Grace *", "3. Edsger *"]);
    assert.deepEqual(await text(p, "header"), ["3 people", "No title", "No title"]);
    await p.click("#star");
    assert.deepEqual(await text(p, ".person"), ["1. Ada **", "2. Grace **", "3. Edsger **"]);
    assert.deepEqual(await text(p, ".empty"), ["Nothing here", "Come back later"]);
    assert.equal(await p.locator(".empty em").count(), 1);
    assert.deepEqual(await text(p, ".twice"), ["2|2"]);
    await p.click("#once");
    assert.deepEqual(await text(p, ".twice"), ["|2"]);
    await p.click("#star");
    await p.click("#once");
    assert.deepEqual(await text(p, ".twice"), ["3|3"]);
  },
  async nested() {
    const p = await open("/nested");
    const rows = () => text(p, "li");
    const renders = async (f) => { await p.evaluate(() => { maps = 0; }); await f(); return p.evaluate(() => maps); };
    await p.evaluate(() => { window.first = document.querySelector("li"); });
    // One row's text and tags; the title counts what is done, so the page's own list runs too.
    assert.equal(await renders(() => p.click("li:nth-child(1) .tag")), 1);
    assert.deepEqual(await rows(), ["Write#now#t2+x", "Test+x"]);
    assert.equal(await renders(() => p.click("li:nth-child(1) .tick")), 2);
    assert.deepEqual(await text(p, "h1"), ["Ada: 2 of 2 done"]);
    await p.click("#add");
    await p.click("#turn");
    assert.deepEqual(await rows(), ["Task 3+x", "Test+x", "Write#now#t2+x"]);
    assert.ok(await p.evaluate(() => first === document.querySelector("li:nth-child(3)")), "the row is moved, not made again");
    await p.click("li:nth-child(2) .remove");
    assert.deepEqual(await rows(), ["Task 3+x", "Write#now#t2+x"]);
    assert.deepEqual(await text(p, "h1"), ["Ada: 1 of 2 done"]);
    await p.click("#rename");
    assert.deepEqual(await text(p, "h1"), ["Grace: 1 of 2 done"]);
    assert.equal(await renders(() => p.click("#older")), 0, "a field nobody shows runs nothing");
  },
  async inputs() {
    const all = (p) => p.locator("#all").textContent();
    const p = await open("/inputs");
    await p.fill("[name=name]", "  Alan ");
    await p.fill("[name=age]", "41");
    await p.fill("[name=about]", "abc");
    await p.check("[value=large]");
    await p.selectOption("select", "no");
    await p.uncheck("[name=news]");
    await p.check("[value=coffee]");
    assert.equal(await all(p), "Alan|41|3|large|no|false|tea+coffee");
    await p.uncheck("[value=tea]");
    await p.click("[type=submit]");
    assert.equal(await p.locator("#sent").textContent(), "Alan|41|3|large|no|false|coffee");
    await p.fill("[name=name]", " ");
    assert.deepEqual(await text(p, ".error"), ["A name, please"]);
    assert.ok(await p.locator("[type=submit]").isDisabled());
    await p.click("#reset");
    assert.equal(await p.locator(".error").count(), 0);
    const seen = () => p.evaluate(() => [...document.querySelectorAll("input,select,textarea")].map((i) => (/radio|checkbox/.test(i.type) ? i.checked : i.value)));
    assert.deepEqual(await seen(), ["Grace", "41", "abc", false, true, "no", false, false, true]);

    // What is typed and ticked before the script is there is kept.
    const q = await open("/inputs", async (q) => {
      await q.fill("[name=name]", "Early");
      await q.fill("[name=about]", "x");
      await q.check("[value=large]");
      await q.selectOption("select", "no");
      await q.uncheck("[name=news]");
      await q.check("[value=coffee]");
    });
    assert.equal(await all(q), "Early|36|1|large|no|false|tea+coffee");
  },
  async dialogs() {
    const p = await open("/dialogs");
    assert.deepEqual(await text(p, ".failed"), ["an empty shelf"]);
    await p.click("#open");
    assert.ok(await p.evaluate(() => document.querySelector(".dialog").parentNode === document.body));
    await p.click("#count");
    await p.click("#count");
    assert.deepEqual(await text(p, "#count"), ["2"]);
    await p.click("#close");
    assert.equal(await p.locator(".dialog").count(), 0);
    await p.click("#next");
    assert.deepEqual(await text(p, ".book"), ["Kindred"]);
    await p.click("#next");
    assert.deepEqual(await text(p, ".late"), ["no book 2 Again"]);
    assert.equal(await p.locator(".book").count(), 0);
    await p.click("#retry");
    assert.deepEqual(await text(p, ".book"), ["Solaris"]);
    assert.equal(await p.locator(".late").count(), 0);
    assert.deepEqual(await text(p, "footer"), ["end"]);
  },
  async shared() {
    const p = await open("/shared");
    const rows = () => text(p, ".row");
    await p.click(".row:nth-of-type(1) .more");
    await p.click("#add");
    assert.deepEqual(await rows(), ["2 milk + x", "1 bread & <butter> + x", "1 thing 2 + x"]);
    // The row in use moves and keeps the focus.
    await p.focus(".row:nth-of-type(3) .more");
    await p.evaluate(() => document.getElementById("turn").click());
    assert.deepEqual(await rows(), ["1 thing 2 + x", "1 bread & <butter> + x", "2 milk + x"]);
    assert.ok(await p.evaluate(() => document.activeElement.className === "more"), "the focus is lost");
    await p.click(".row:nth-of-type(2) .drop");
    assert.deepEqual(await text(p, "h1"), ["2 things add turn"]);
    await p.click("#dot");
    assert.deepEqual(await p.evaluate(() => [...document.querySelectorAll("circle")].map((c) => c instanceof SVGCircleElement && c.getBBox().x)), [1, 11, 21]);
  },
  // An error after the data has come: in what the page waited for (a) and in what came after the page (b).
  async loads() {
    const seen = { a: "empty-now is empty Again", b: "empty-soon is empty Again" };
    for (const order of ["script first", "content first"]) {
      const page = await browser.newPage();
      page.setDefaultTimeout(4000);
      page.on("console", (m) => said.push(`${order}: ${m.text()}`));
      page.on("pageerror", (e) => said.push(`${order}: ${e}`));
      const asked = [];
      page.on("request", (r) => r.url().includes("/api/") && asked.push(r.url().split("/api/")[1]));
      if (order === "content first") await page.route("**/browser.js", async (r) => { await new Promise((d) => setTimeout(d, 700)); await r.continue(); });
      const script = page.waitForResponse("**/browser.js");
      await page.goto(`${base}/loads`, { waitUntil: "commit" });
      await page.waitForSelector("footer");
      // The page itself: (a) has failed already, (b) and (c) wait.
      assert.equal((await page.locator("#a").textContent()).trim(), seen.a);
      assert.equal(await page.locator(".needed").count(), 0);
      assert.deepEqual(await text(page, ".wait"), ["empty-soon …", "slower …", "good …"]);
      await page.evaluate(() => { window.end = document.querySelector("footer"); });
      await page.waitForSelector(".later");
      await script;
      await page.waitForTimeout(100);
      assert.equal((await page.locator("#b").textContent()).trim(), seen.b);
      assert.deepEqual(await text(page, ".later"), ["good <1>"]);
      assert.deepEqual(await text(page, "h2"), []);
      assert.ok(await page.evaluate(() => end === document.querySelector("footer") && document.querySelectorAll("template").length === 0), "the rest of the page stays");
      assert.deepEqual(asked, []);
      await page.click("#a button");
      await page.waitForSelector(".needed >> nth=1");
      assert.deepEqual(await text(page, ".needed"), ["empty-now <1>", "beside <1>"]);
      await page.click("#b button");
      await page.waitForSelector(".later >> nth=2");
      assert.deepEqual(await text(page, ".later"), ["empty-soon <1>", "slower <1>", "good <1>"]);
      assert.deepEqual(await text(page, "h2"), ["Needed", "Later"]);
      assert.equal(await page.locator(".failed").count(), 0);
      assert.ok(asked.includes("empty-now") && asked.includes("empty-soon"), `${asked}`);
      await page.close();
    }
  },
};
let bad = 0;
for (const [name, check] of Object.entries(checks)) {
  try {
    await check();
    assert.deepEqual(said.splice(0), []);
    console.log(`second ${name}: ok`);
  } catch (e) {
    bad++;
    console.log(`second ${name}: ${e.message.slice(0, 700)}\n${e.stack.split("\n").filter((l) => l.includes("second.mjs")).slice(0, 2).join("\n")}\n${said.splice(0).join("\n")}`);
  }
}
await browser.close();
process.exit(bad ? 1 : 0);
