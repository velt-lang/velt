// What it costs that the loop calls its renderer through an object: 1,000 rows, every row's three
// texts and its class change; first show of 1,000 rows. "direct": the page's functions named in the loop.
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { build } from "esbuild";
const { chromium } = createRequire(import.meta.url)("playwright");
const dir = new URL(".", import.meta.url).pathname;
const program = (other) => `
import { ATTR, LIST, make, mark, part, TEXT } from "./loop.js";
import { lines, page } from "./renderers.js";
const row = (tag) => part([tag, {}, ["b", {}, " "], ["i", {}, " "], ["u", {}, " "]], null, [ATTR, "", 3, (i, o) => (i.n % 2 ? "odd" : "even"), "class"], [TEXT, "00", 3, (i, o) => o.item.a + i.n], [TEXT, "10", 3, (i, o) => o.item.b + i.n], [TEXT, "20", 3, (i, o) => o.item.id + i.n]);
const List = (tag) => part([tag, {}, 0], (i, l) => { i.l = l; i.n = 0; }, [LIST, "0", 2, (i) => i.l, (x) => x.id, row("p")]);
const data = Array.from({ length: 1000 }, (_, id) => ({ id, a: "name " + id + " ", b: "text " + id + " " }));
const P = List("main"), L = List("col");
async function run(def, r, rounds) {
  const show = [], change = [];
  for (let k = 0; k < rounds; k++) {
    let t = performance.now(), it;
    for (let j = 0; j < 3; j++) it = make(def, r, null, data);
    show.push((performance.now() - t) / 3);
    t = performance.now();
    for (let j = 0; j < 10; j++) { it.n++; it.patch(2); }
    change.push((performance.now() - t) / 10);
  }
  const mid = (l) => l.sort((a, b) => a - b)[l.length >> 1];
  return [mid(show), mid(change)];
}
globalThis.go = async () => { ${other ? "await run(L, lines, 40);" : ""} return await run(P, page, 60); };`;
const forms = { direct: [false, true], "through the renderer": [false, false], "and two renderers in the program": [true, false] };
const browser = await chromium.launch(), all = {};
for (let k = 0; k < 7; k++) for (const name in forms) {
  const [other, direct] = forms[name];
  const plugins = direct ? [{ name: "direct", setup(b) { b.onLoad({ filter: /loop\.js$/ }, () => ({ contents: `import { page } from "./renderers.js";\n${readFileSync(dir + "loop.js", "utf8").replaceAll("const { r } = it", "const r = page")}`, resolveDir: dir })); } }] : [];
  const js = (await build({ stdin: { contents: program(other), resolveDir: dir }, bundle: true, write: false, format: "iife", plugins })).outputFiles[0].text;
  const p = await browser.newPage();
  await p.addScriptTag({ content: js });
  (all[name] ??= []).push(await p.evaluate(() => go()));
  await p.close();
}
const mid = (l) => l.sort((a, b) => a - b)[l.length >> 1];
for (const name in all) console.log(`${name.padEnd(36)} first show ${mid(all[name].map((x) => x[0])).toFixed(3)} ms, 4,000 changes ${mid(all[name].map((x) => x[1])).toFixed(3)} ms`);
await browser.close();
