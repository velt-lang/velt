// Where the script time of one action goes, by function. usage: node profile.mjs <model> <tenth|swap|mark|tree> [rows] [times]
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
const { chromium } = createRequire(import.meta.url)("playwright");
const [model, action, n = "10000", times = "20"] = process.argv.slice(2);
const at = (p) => new URL(p, import.meta.url).pathname;
execFileSync("node", [at("build.mjs"), "names"]);
const browser = await chromium.launch();
const page = await browser.newPage();
await page.setContent("<body></body>");
await page.addScriptTag({ type: "module", content: readFileSync(at(`../../out/browser/${model}.js`), "utf8") });
await page.evaluate((n) => { const d = document.createElement("div"); document.body.append(d); window.ops = bench.rows(d, n, false); }, +n);
const cdp = await page.context().newCDPSession(page);
await cdp.send("Profiler.enable"); await cdp.send("Profiler.setSamplingInterval", { interval: 100 }); await cdp.send("Profiler.start");
const ms = await page.evaluate(async ({ action, times }) => {
  const t = [];
  for (let i = 0; i < times; i++) {
    const d = document.createElement("div");
    const a = performance.now();
    if (action === "tree" || action === "plain") bench[action](d); else if (action === "mark") ops.mark(String(i)); else ops[action]();
    await null; await null; await null;
    t.push(performance.now() - a);
    await new Promise((r) => setTimeout(r));
  }
  return t.map((x) => x.toFixed(1)).join(" ");
}, { action, times: +times });
const { profile } = await cdp.send("Profiler.stop");
const self = new Map(), by = new Map(profile.nodes.map((x) => [x.id, x]));
profile.samples.forEach((id, i) => { const f = by.get(id).callFrame, k = `${f.functionName || "(anonymous)"}:${f.lineNumber}`; self.set(k, (self.get(k) ?? 0) + profile.timeDeltas[i] / 1000); });
console.log(model, action, "ms each:", ms);
for (const [k, v] of [...self].filter(([k]) => !/^\((idle|program)/.test(k)).sort((a, b) => b[1] - a[1]).slice(0, 14)) console.log(`${(v / +times).toFixed(2).padStart(8)} ms  ${k}`);
await browser.close();
