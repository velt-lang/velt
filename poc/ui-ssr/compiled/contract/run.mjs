// The three libraries, and the one output with both timings: the same page after every step.
import { createRequire } from "node:module";
import babel from "@babel/core";
import { build } from "esbuild";
import { readFileSync } from "node:fs";
import { blocks } from "../../b/transform.mjs";
const { chromium } = createRequire(import.meta.url)("playwright");
const at = (p) => new URL(p, import.meta.url).pathname;
const solid = { name: "solid", setup(b) { b.onLoad({ filter: /\.tsx$/ }, async (a) => ({ loader: "js", contents: (await babel.transformAsync(readFileSync(a.path, "utf8"), { filename: a.path, configFile: false, presets: ["babel-preset-solid", "@babel/preset-typescript"] })).code })); } };
const common = { bundle: true, format: "iife", write: false, define: { __DEV__: "false", "process.env.NODE_ENV": '"production"' }, conditions: ["production"], nodePaths: [at("../../bench/node/node_modules")] };
const js = async (o) => (await build({ ...common, ...o })).outputFiles[0].text;
const out = await js({ entryPoints: [at("out.js")], globalName: "out" });
const forms = {
  ours: await js({ entryPoints: [at("ours.tsx")], plugins: [blocks], alias: { "ui/block": at("../../b/ui/browser/block.ts"), ui: at("../../b/ui/browser/index.ts") } }),
  solid: await js({ entryPoints: [at("solid.tsx")], plugins: [solid] }),
  sigx: await js({ entryPoints: [at("sigx.tsx")], jsx: "automatic", jsxImportSource: "sigx" }),
  "output, later": out,
  "output, now": `${out};out.setTiming("now")`,
};
const browser = await chromium.launch();
let want = null, bad = 0;
for (const name in forms) {
  const p = await browser.newPage();
  p.on("pageerror", (e) => (bad++, console.log(name, String(e))));
  await p.setContent('<div id="root"></div>');
  await p.addScriptTag({ content: forms[name] });
  const got = await p.evaluate(async () => {
    const root = document.querySelector("#root"), seen = [];
    const look = async () => { await new Promise((r) => setTimeout(r)); seen.push(root.innerHTML.replace(/<!--.*?-->/g, "")); };
    start(root);
    await look();
    // Add twice, close, open again (the count must still be right), add, close, open.
    for (const s of ["add", "add", "toggle", "toggle", "add", "toggle", "toggle", "add"]) root.querySelector(`.${s}`).click(), await look();
    // Two changes before the page is made again.
    root.querySelector(".add").click(); root.querySelector(".toggle").click(); await look();
    root.querySelector(".toggle").click(); await look();
    return seen;
  });
  want ??= got;
  const i = got.findIndex((h, i) => h !== want[i]);
  if (i >= 0) bad++;
  console.log(name, i < 0 ? `same page in ${got.length} steps` : `DIFFERS at step ${i}:\n${got[i]}\n${want[i]}`);
  if (name === "ours") console.log(want.at(-1));
}
await browser.close();
process.exit(bad ? 1 : 0);
