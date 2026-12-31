// Times each action in Chromium: script time until the page has changed (its queued work
// included, painting not), median of the rounds, the models in turn; and what it allocates.
// usage: node run.mjs [rounds] [rows…]
import { createRequire } from "node:module";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
const { chromium } = createRequire(import.meta.url)("playwright");
const rounds = Number(process.argv[2] ?? 7), sizes = process.argv.slice(3).map(Number);
if (sizes.length === 0) sizes.push(1000, 10000);
const models = (process.env.MODELS ?? "a b sigx").split(" ");
const browser = await chromium.launch({ args: ["--enable-precise-memory-info", "--js-flags=--expose-gc --max-semi-space-size=256 --min-semi-space-size=256"] });
const all = {};

async function once(model, n) {
  const page = await browser.newPage();
  const bad = [];
  page.on("pageerror", (e) => bad.push(String(e))); page.on("console", (m) => m.type() === "error" && bad.push(m.text()));
  await page.setContent("<!doctype html><body></body>");
  await page.addScriptTag({ type: "module", content: readFileSync(new URL(`../../out/browser/${model}.js`, import.meta.url), "utf8") });
  const got = await page.evaluate(async ({ n, model }) => {
    const out = {};
    const settle = () => new Promise((r) => { const c = new MessageChannel(); c.port1.onmessage = r; c.port2.postMessage(0); });
    const fresh = () => { document.body.replaceChildren(); const d = document.createElement("div"); document.body.append(d); return d; };
    async function time(name, act) {
      await settle(); gc();
      const m = performance.memory.usedJSHeapSize, t = performance.now();
      const r = act();
      // Everything queued as microtasks has run after this.
      await null; await null; await null;
      const ms = performance.now() - t;
      out[name] = [ms, Math.max(0, performance.memory.usedJSHeapSize - m)];
      await settle();
      return r;
    }
    const warm = fresh(); bench.rows(warm, 200, false); await settle();
    let root = fresh(), ops;
    ops = await time("first show", () => bench.rows(root, n, false));
    const $ = (s) => root.querySelector(s), rows = () => root.querySelectorAll("li").length, check = (ok, what) => { if (!ok) throw new Error(`${model}: ${what}`); };
    check(rows() === n, "first show");
    const button = root.querySelectorAll("button")[n / 2], was = button.textContent;
    await time("like in one row", () => button.click());
    check(button.textContent !== was, `like ${button.textContent}`);
    await time("like again", () => button.click());
    await time("signal every row reads", () => ops.mark("x")); check($("li:last-child .mark").textContent === "x", "mark");
    await time("filter, 1st key", () => ops.filter("r")); 
    await time("filter, 2nd key", () => ops.filter("ri")); const some = rows(); check(some > 0 && some < n, "filter");
    await time("filter cleared", () => ops.filter("")); check(rows() === n, "filter cleared");
    await time("every 10th row changed", () => ops.tenth()); check($("li a").textContent.endsWith("!"), "tenth");
    const second = $("li:nth-child(2)");
    await time("swap two rows", () => ops.swap()); check($(`li:nth-child(${n - 1})`) === second, "swap keeps the nodes");
    await time("add 1,000 rows", () => ops.add(1000)); check(rows() === n + 1000, "add");
    await time("clear", () => ops.clear()); check(rows() === 0, "clear");
    if (model !== "sigx") {
      root = fresh(); bench.rows(root, n, false); await settle();
      const html = root.innerHTML; root = fresh(); root.innerHTML = html; const li = $("li:nth-child(5)");
      await time("hydrate", () => bench.rows(root, n, true)); check($("li:nth-child(5)") === li && rows() === n && root.innerHTML === html, "hydrate");
      const b = $("li:nth-child(5) button"), w = b.textContent; b.click(); await settle(); check(b.textContent !== w, "alive");
    }
    root = fresh(); let set = await time("deep tree, 2,047 components", () => bench.tree(root));
    await time("one leaf of it", () => set("new")); check([...root.querySelectorAll("b")].some((b) => b.textContent === "new"), "leaf");
    if (bench.plain) {
      root = fresh(); set = await time("the same, plain functions", () => bench.plain(root));
      await time("one leaf of that", () => set("new")); check([...root.querySelectorAll("b")].some((b) => b.textContent === "new"), "plain leaf");
    }
    root = fresh(); bench.form(root); await settle();
    const input = root.querySelectorAll("input")[4];
    await time("a key in a form of 10 inputs", () => { input.value += "!"; input.dispatchEvent(new Event("input", { bubbles: true })); });
    check(root.querySelector("p").textContent.includes("value 4!"), "form");
    return out;
  }, { n, model });
  assert.deepEqual(bad, []);
  await page.close();
  for (const k in got) ((all[`${n}|${k}`] ??= {})[model] ??= []).push(got[k]);
}
const median = (xs) => xs.sort((a, b) => a - b)[Math.floor(xs.length / 2)];
for (const n of sizes) for (let r = 0; r < rounds; r++) for (const m of models) await once(m, n);
await browser.close();
for (const n of sizes) {
  console.log(`\n${n} rows${" ".repeat(24)}${models.map((m) => `${m.padStart(9)} ms  KB`.padStart(22)).join("")}`);
  for (const k in all) if (k.startsWith(`${n}|`)) console.log(k.split("|")[1].padEnd(30) + models.map((m) => { const v = all[k][m]; return v ? `${median(v.map((x) => x[0])).toFixed(2).padStart(12)} ${(median(v.map((x) => x[1])) / 1024).toFixed(0).padStart(8)}` : "-".padStart(21); }).join(" "));
}
