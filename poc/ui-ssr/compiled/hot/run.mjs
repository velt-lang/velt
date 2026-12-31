// From a save to the page: the book shop, its files written by Velt's trial writer
// (crates/velt_syntax/examples/js.rs) one by one, loaded as modules, no bundle. What a dev server
// would do is played by this file. usage: node run.mjs [rounds]
import { execFile } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, watch, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "esbuild";
const { chromium } = createRequire(import.meta.url)("playwright");
const at = (p) => new URL(p, import.meta.url).pathname;
const writer = at("../../../../target/debug/examples/js"), rounds = Number(process.argv[2] ?? 9);
const dir = mkdtempSync(join(tmpdir(), "hot-"));
cpSync(at("../../b/app/src"), join(dir, "src"), { recursive: true });

// The library once, as two modules that share one state.
const lib = await build({ entryPoints: { ui: at("ui.ts"), block: at("block.ts") }, bundle: true, splitting: true, format: "esm", target: "es2022", outdir: "/lib", write: false, define: { __DEV__: "true" }, alias: { core: at("../../b/ui/browser/index.ts") } });
const files = new Map(lib.outputFiles.map((f) => [f.path, f.text]));
const books = Array.from({ length: 50 }, (_, i) => ({ id: i + 1, title: `Book ${i + 1}`, author: "Le Guin", year: 1970, likes: i % 5 }));
const page = `<!doctype html><body><div id="app"></div>
<script type="importmap">{"imports":{"ui":"/lib/ui.js","ui/block":"/lib/block.js"}}</script>
<script type="module">
import { mount } from "ui"; import { App } from "/src/App.tsx";
history.replaceState(null, "", "/books");
mount(App, document.getElementById("app"));
new EventSource("/hot").onmessage = async (e) => { try { await import(e.data); } catch (x) { console.error(String(x)); } };
</script></body>`;
const written = (path) => new Promise((ok, no) => execFile(writer, ["--dev", path, join(dir, path)], (e, out, err) => (e ? no(new Error(err)) : ok(out))));
const clients = new Set();
const server = createServer(async (q, a) => {
  const url = new URL(q.url, "http://x"), path = url.pathname;
  const send = (type, text) => a.writeHead(200, { "content-type": type }).end(text);
  if (path === "/hot") return a.writeHead(200, { "content-type": "text/event-stream" }), a.write(": hello\n\n"), clients.add(a);
  if (files.has(path)) return send("text/javascript", files.get(path));
  if (path === "/api/books") return send("application/json", JSON.stringify(books));
  if (path.endsWith("/like")) return send("application/json", JSON.stringify((books[path.split("/")[3] - 1].likes += 1)));
  if (path.startsWith("/src/")) {
    const file = ["", ".ts", ".tsx"].map((x) => path.slice(1) + x).find((f) => /\.tsx?$/.test(f) && existsSync(join(dir, f)));
    // One address for a module, however it is imported.
    if (`/${file}` !== path) return a.writeHead(302, { location: `/${file}` }).end();
    return written(file).then((js) => send("text/javascript", js), (e) => a.writeHead(500).end(String(e)));
  }
  send("text/html", page);
});
await new Promise((ok) => server.listen(0, ok));
let n = 0, last = "";
watch(join(dir, "src"), { recursive: true }, (_, name) => {
  const text = readFileSync(join(dir, "src", name), "utf8");
  if (text === "" || text === last) return;
  last = text;
  for (const c of clients) c.write(`data: /src/${name}?v=${++n}\n\n`);
});

const browser = await chromium.launch(), p = await browser.newPage(), said = [];
p.on("console", (m) => said.push(m.text())), p.on("pageerror", (e) => said.push(String(e)));
await p.goto(`http://localhost:${server.address().port}/books`);
await p.waitForSelector(".book");
// State to keep: a filter, a like, the focus, and a mark on an element that must stay.
await p.fill(".filter", "book 1");
await p.locator(".like").nth(1).click();
await p.waitForFunction((n) => document.querySelectorAll(".like")[1].textContent.trim() === `♥ ${n}`, 5);
await p.focus(".filter");
await p.evaluate(() => (document.querySelector(".filter").mine = true));
const state = () => p.evaluate(() => ({ filter: document.querySelector(".filter").value, rows: document.querySelectorAll(".book").length, like: document.querySelectorAll(".like")[1].textContent.trim(), focus: document.activeElement.className }));
const before = await state();

async function save(name, change, seen) {
  const file = join(dir, "src", name), was = readFileSync(file, "utf8"), now = change(was);
  if (now === was) throw new Error(`${name}: nothing changed`);
  await p.evaluate((seen) => {
    globalThis.shown = new Promise((ok) => {
      const look = new MutationObserver(() => { if (new Function(`return ${seen}`)()) { look.disconnect(); requestAnimationFrame(() => ok(Date.now())); } });
      look.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
    });
  }, seen);
  const t = Date.now();
  writeFileSync(file, now);
  const done = await Promise.race([p.evaluate(() => globalThis.shown), new Promise((ok) => setTimeout(() => ok(null), 3000))]);
  if (done === null) throw new Error(`${name}: not seen. ${said.join("; ")}`);
  return done - t;
}
const mid = (l) => l.sort((a, b) => a - b)[l.length >> 1], times = { text: [], structure: [], setup: [] };
for (let i = 0; i < rounds; i++) {
  times.text.push(await save("App.tsx", (s) => s.replace(/Books on Velt\d*/, `Books on Velt${i}`), `document.querySelector("strong").textContent === "Books on Velt${i}"`));
  times.structure.push(await save("pages/BookList.tsx", (s) => (i % 2 === 0 ? s.replace('<span class="author">', '<em class="new">new</em>\n        <span class="author">') : s.replace(/<em class="new">new<\/em>\n\s*/, "")), `(document.querySelector(".new") !== null) === ${i % 2 === 0}`));
  times.setup.push(await save("pages/BookList.tsx", (s) => (i % 2 === 0 ? s.replace("  const count = signal(props.book.likes);", '  const extra = signal("x");\n  const count = signal(props.book.likes);').replace("♥ {count.value}", "♥ {count.value}{extra.value}") : s.replace('  const extra = signal("x");\n', "").replace("{extra.value}", "")), `document.querySelector(".like").textContent.endsWith("x") === ${i % 2 === 0}`));
}
await p.evaluate(() => (document.querySelector(".filter").mine = true));
// An even number of changes would leave the source as it was; take the last ones back.
writeFileSync(join(dir, "src/pages/BookList.tsx"), readFileSync(at("../../b/app/src/pages/BookList.tsx"), "utf8"));
await p.waitForFunction(() => document.querySelector(".new") === null && !document.querySelector(".like").textContent.endsWith("x"));
const after = await state();
console.log("before", JSON.stringify(before), "\nafter ", JSON.stringify(after), JSON.stringify(before) === JSON.stringify(after) ? "\nkept" : "\nLOST");
const mine = await p.evaluate(() => document.querySelector(".filter").mine === true);
console.log(`after a save of the row alone, the input above the list is ${mine ? "still the same" : "ANOTHER"} element`);
for (const k in times) console.log(k.padEnd(10), `median ${mid(times[k])} ms, most ${Math.max(...times[k])} ms, from the save to the next picture`);
if (said.length > 0) console.log(said.slice(0, 5));
await browser.close();
process.exit(0);
