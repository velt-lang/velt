// One program, two renderers: a page and a terminal's lines. By hand, as the compiler would write it.
// `Cart` keeps the count and has no tag of its own library's renderers: it is compiled once and
// both use it. What stands between its tags is written with each renderer's own tags.
//
//   const Cart = component<{ children: (c: { count: number; add: () => void }) => Element }>((props) => {
//     const count = signal(0);
//     const add = () => { count.value += 1; };
//     return () => props.children({ count: count.value, add });
//   });
//   <main><Cart>{({ count, add }) => <p class={count > 1 ? "many" : "few"}>{count}<button onClick={add}>Add</button></p>}</Cart></main>
//   <col><Cart>{({ count, add }) => <row bold={count > 1}>{count}<key onPress={add}>Add</key></row>}</Cart></col>
import { createRequire } from "node:module";
import { build } from "esbuild";
const { chromium } = createRequire(import.meta.url)("playwright");
const dir = new URL(".", import.meta.url).pathname;
const program = `
import { ATTR, CHILD, EVENT, make, mark, ONE, part, piece, TEXT } from "./loop.js";
import { lines, page, press, printed, root } from "./renderers.js";
const Cart = part(0, (i, c) => { i.c = c; i.n = 0; i.add = () => { i.n += 1; mark(i, 2); }; },
  [ONE, "", 3, (i) => i.c, (i) => ({ count: i.n, add: i.add })]);
Cart.given = (i, c) => { i.c = c; };

const body = part(["p", {}, " ", ["button", {}, "Add"]], null,
  [ATTR, "", 1, (i, o) => (o.item.count > 1 ? "many" : "few"), "class"], [TEXT, "0", 1, (i, o) => o.item.count], [EVENT, "1", 0, (i, e, o) => o.item.add(), "click"]);
const OnPage = part(["main", {}, 0], (i) => { i.p = piece(i, body); }, [CHILD, "0", 1, (i) => [i.p], Cart]);
const line = part(["row", {}, " ", ["key", {}, "Add"]], null,
  [ATTR, "", 1, (i, o) => o.item.count > 1, "bold"], [TEXT, "0", 1, (i, o) => o.item.count], [EVENT, "1", 0, (i, e, o) => o.item.add(), "press"]);
const OnLines = part(["col", {}, 0], (i) => { i.p = piece(i, line); }, [CHILD, "0", 1, (i) => [i.p], Cart]);

const onPage = make(OnPage, page, null), onLines = make(OnLines, lines, null), screen = root(onLines.el);
document.body.append(onPage.el);
globalThis.steps = async () => {
  const seen = [], look = async () => { await null; seen.push([document.body.querySelector("main").textContent, document.body.querySelector("p").className, printed(screen)].join(" | ")); };
  await look();
  document.querySelector("button").click(); await look();
  press(screen, "Add"); press(screen, "Add"); await look();
  document.querySelector("button").click(); await look();
  return seen;
};`;
const js = (await build({ stdin: { contents: program, resolveDir: dir }, bundle: true, write: false, format: "iife" })).outputFiles[0].text;
const browser = await chromium.launch();
const p = await browser.newPage();
p.on("pageerror", (e) => console.log(String(e)));
await p.setContent("<body></body>");
await p.addScriptTag({ content: js });
const seen = await p.evaluate(() => steps());
await browser.close();
const want = ["0Add | few | 0[Add]", "1Add | few | 0[Add]", "1Add | few | *2[Add]*", "2Add | many | *2[Add]*"];
console.log(seen.join("\n"));
const same = JSON.stringify(seen) === JSON.stringify(want);
console.log(same ? "as wanted" : `WANTED\n${want.join("\n")}`);
process.exit(same ? 0 : 1);
