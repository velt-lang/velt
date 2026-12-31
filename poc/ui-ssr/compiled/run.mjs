// The list page in Chromium, each form in turn. The page's HTML is compared after every step
// before anything is timed. usage: node run.mjs [rows] [rounds] [forms…]
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { build } from "esbuild";
const { chromium } = createRequire(import.meta.url)("playwright");
const n = Number(process.argv[2] ?? 1000), rounds = Number(process.argv[3] ?? 15);
const forms = process.argv.length > 4 ? process.argv.slice(4) : ["a", "b", "solid", "solid-tuned", "direct", "lazy", "table"];
const out = new URL("../out/compiled/", import.meta.url);
await build({ entryPoints: ["browser/data.ts"], outfile: new URL("data.mjs", out).pathname, logLevel: "warning" });
const { makeBooks } = await import(new URL("data.mjs", out));

const text = (s) => String(s).replaceAll("&", "&amp;").replaceAll("<", "&lt;");
const plain = `<p><input class="filter"><span class="count">${n} of ${n}</span></p><ul class="books">${makeBooks(n).map((b) => `<li class="book"><a href="/books/${b.id}">${text(b.title)}</a><span class="author">${text(b.author)}, ${b.year}</span><button class="like">♥ ${b.likes}</button></li>`).join("")}</ul>`;

/** Runs in the page. */
async function steps({ html, books, check, warm }) {
  const root = document.querySelector("#root"), page = globalThis.page, times = {}, seen = {};
  const seenHtml = () => root.innerHTML.replace(/<!--.*?-->/g, "").replace(/ (data-hk|value)="[^"]*"/g, "").replace(/ data-hk=[^ >]*/g, "");
  const time = async (name, count, run) => {
    const t = performance.now();
    for (let i = 0; i < count; i++) {
      run(i);
      await null;
    }
    const script = performance.now() - t;
    root.offsetHeight;
    times[name] = script / count;
    if (count === 1) times[name + ", laid out"] = performance.now() - t;
    if (check) seen[name] = seenHtml();
  };
  const like = (i) => root.querySelectorAll(".like")[i].click();
  const type = (s) => {
    const input = root.querySelector(".filter");
    input.value = s;
    input.dispatchEvent(new InputEvent("input", { bubbles: true }));
  };
  const n = books.length, buttons = () => [...root.querySelectorAll(".like")];
  root.innerHTML = html;
  root.offsetHeight;
  await time("hydrate", 1, () => page.hydrate(root, books));
  await time("first like after it", 1, () => like(n >> 1));
  page.unmount();
  root.textContent = "";
  // Taking the page before down is not part of showing the next one.
  root.offsetHeight;
  await new Promise((r) => setTimeout(r));
  gc();
  await time("show", 1, () => page.mount(root, books));
  let b = buttons();
  await time("like in one row", 200, (i) => b[(i * 7) % n].click());
  await time("select a row", 100, (i) => page.select(1 + ((i * 13) % n)));
  await time("filter to fewer", 1, () => type("1"));
  await time("filter back to all", 1, () => type(""));
  await time("swap two rows", 1, () => page.setBooks((l) => ((l = [...l]), ([l[1], l[n - 2]] = [l[n - 2], l[1]]), l)));
  await time("another title in one row", 1, () => page.setBooks((l) => l.map((x, i) => (i === 500 ? { ...x, title: "Another & better" } : x))));
  await time("clear", 1, () => page.setBooks(() => []));
  page.unmount();
  return { times, seen };
}

const browser = await chromium.launch({ args: ["--js-flags=--expose-gc"] });
async function open(form) {
  const p = await browser.newPage();
  p.on("pageerror", (e) => console.log(form, String(e)));
  p.on("console", (m) => console.log(form, m.text()));
  let html = plain, head = "";
  if (form.startsWith("solid")) {
    const s = await import(new URL(`${form}.server.mjs`, out));
    html = s.html(makeBooks(n));
    head = s.head();
  }
  await p.setContent(`<!doctype html><html><head>${head}</head><body><div id="root"></div></body></html>`);
  await p.addScriptTag({ content: readFileSync(new URL(`${form}.js`, out), "utf8"), type: "module" });
  await p.waitForFunction(() => globalThis.page !== undefined);
  return { p, html };
}
const books = makeBooks(n), seen = {}, all = {}, heap = {};
for (const form of forms) {
  const { p, html } = await open(form);
  seen[form] = (await p.evaluate(steps, { html, books, check: true })).seen;
  const cdp = await p.context().newCDPSession(p);
  const used = async () => (await cdp.send("HeapProfiler.collectGarbage"), (await cdp.send("Runtime.getHeapUsage")).usedSize);
  await p.evaluate((b) => ((globalThis.books = b), undefined), books);
  const before = await used();
  await p.evaluate(() => page.mount(document.querySelector("#root"), books));
  heap[form] = (await used()) - before;
  await p.close();
}
const known = seen[forms.at(-1)];
for (const form of forms) for (const step in known) if (seen[form][step] !== known[step]) {
  let i = 0;
  while (seen[form][step][i] === known[step][i]) i++;
  console.log(`DIFFERS ${form} "${step}": ${seen[form][step].slice(i - 40, i + 60)} | ${known[step].slice(i - 40, i + 60)}`);
}
for (let r = 0; r < rounds; r++) for (const form of forms) {
  const { p, html } = await open(form);
  for (let i = 0; i < 4; i++) await p.evaluate(steps, { html, books }); // warm code
  await p.evaluate(() => gc());
  const { times } = await p.evaluate(steps, { html, books });
  for (const k in times) ((all[k] ??= {})[form] ??= []).push(times[k]);
  await p.close();
}
const mid = (l) => l.sort((a, b) => a - b)[l.length >> 1];
console.log(`${n} rows, ms: median (best) of ${rounds}\n| | ${forms.join(" | ")} |`);
for (const k in all) console.log(`| ${k} | ${forms.map((f) => `${mid(all[k][f]).toFixed(3)} (${all[k][f][0].toFixed(3)})`).join(" | ")} |`);
console.log(`| JS memory of the page, KB | ${forms.map((f) => (heap[f] / 1024).toFixed(0)).join(" | ")} |`);
await browser.close();
