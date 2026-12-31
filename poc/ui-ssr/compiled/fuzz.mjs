// Random steps on the two hand-compiled forms against the plain meaning of model B: the render
// function run again on the state, the state of a row kept by its key while it is shown.
// usage: node fuzz.mjs [runs]
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
const { chromium } = createRequire(import.meta.url)("playwright");
const browser = await chromium.launch();
let bad = 0;
for (const form of ["direct", "lazy", "table"]) {
  const p = await browser.newPage();
  p.on("pageerror", (e) => (bad++, console.log(form, String(e))));
  await p.setContent('<div id="root"></div>');
  await p.addScriptTag({ content: readFileSync(new URL(`../out/compiled/${form}.js`, import.meta.url), "utf8"), type: "module" });
  const said = await p.evaluate(async (runs) => {
    const esc = (s) => String(s).replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
    const root = document.querySelector("#root");
    let seed = 7;
    const rnd = (n) => ((seed = (seed * 48271) % 2147483647), seed % n);
    for (let run = 0; run < runs; run++) {
      let id = 0, filter = "", selected = 0, log = [];
      const book = () => ({ id: ++id, title: `T${rnd(30)} & <b>`, author: `A${rnd(4)}`, year: 1900 + rnd(100), likes: rnd(9) });
      let books = Array.from({ length: rnd(12) }, book);
      const counts = new Map(); // setup's state of the rows shown
      const render = () => {
        const shown = books.filter((b) => `${b.title} ${b.author}`.toLowerCase().includes(filter.toLowerCase()));
        for (const k of counts.keys()) if (!shown.some((b) => b.id === k)) counts.delete(k);
        for (const b of shown) if (!counts.has(b.id)) counts.set(b.id, b.likes);
        return `<p><input class="filter"><span class="count">${shown.length} of ${books.length}</span></p><ul class="books">${shown.map((b) => `<li class="${b.id === selected ? "book on" : "book"}"><a href="/books/${b.id}">${esc(b.title)}</a><span class="author">${esc(b.author)}, ${b.year}</span><button class="like">♥ ${counts.get(b.id)}</button></li>`).join("")}</ul>`;
      };
      if (rnd(2)) (root.innerHTML = render()), page.hydrate(root, books);
      else (root.textContent = ""), page.mount(root, books), render();
      for (let i = 0; i < 25; i++) {
        for (let k = 1 + rnd(3); k > 0; k--) {
          const what = rnd(8), buttons = root.querySelectorAll(".like");
          log.push(what);
          if (what <= 1 && buttons.length > 0) {
            const b = buttons[rnd(buttons.length)], key = Number(b.parentNode.firstChild.getAttribute("href").slice(7));
            b.click();
            counts.set(key, counts.get(key) + 1);
          } else if (what === 2) page.select((selected = rnd(id + 2)));
          else if (what === 3) {
            const input = root.querySelector(".filter");
            input.value = filter = ["", "", "t1", "a2", "t2"][rnd(5)];
            input.dispatchEvent(new InputEvent("input", { bubbles: true }));
          } else if (what >= 4) {
            const l = [...books];
            if (what === 4) l.splice(rnd(l.length + 1), 0, book(), book());
            else if (what === 5) l.splice(rnd(l.length + 1), rnd(4));
            else if (what === 6 && l.length > 0) { const at = rnd(l.length); l[at] = { ...l[at], title: `T${rnd(30)}`, likes: 50 + rnd(9) }; }
            else l.sort(() => rnd(3) - 1);
            books = l;
            page.setBooks(() => l);
          }
        }
        await null;
        const want = render(), got = root.innerHTML;
        if (got !== want) return `run ${run} step ${i} after ${log.slice(-6)}:\n${got}\n${want}`;
      }
      page.unmount();
    }
    return "";
  }, Number(process.argv[2] ?? 2000));
  console.log(form, said === "" ? "same as rendering again" : (bad++, said));
}
await browser.close();
process.exit(bad ? 1 : 0);
