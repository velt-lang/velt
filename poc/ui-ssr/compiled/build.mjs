import { build } from "esbuild";
import babel from "@babel/core";
import { readFileSync, writeFileSync } from "node:fs";
import { blocks } from "../b/transform.mjs";
const at = (p) => new URL(p, import.meta.url).pathname;
const out = new URL("../out/compiled/", import.meta.url).pathname;
const solid = (generate) => ({
  name: "solid",
  setup(b) {
    b.onLoad({ filter: /solid\.tsx$/ }, async (a) => ({
      contents: (await babel.transformAsync(readFileSync(a.path, "utf8"), {
        filename: a.path, configFile: false,
        presets: [["babel-preset-solid", { generate, hydratable: true }], ["@babel/preset-typescript", {}]],
      })).code,
      loader: "js",
    }));
  },
});
const all = { bundle: true, format: "esm", target: "es2022", logLevel: "warning" };
const browser = { ...all, minify: true, define: { __DEV__: "false" } };
await build({ ...browser, entryPoints: ["browser/a.tsx"], outfile: `${out}a.js`, tsconfig: "../app/tsconfig.json" });
await build({ ...browser, entryPoints: ["browser/b.tsx"], outfile: `${out}b.js`, plugins: [blocks], alias: { "ui/block": at("../b/ui/browser/block.ts"), ui: at("../b/ui/browser/index.ts") } });
for (const f of ["direct", "lazy", "table"]) await build({ ...browser, entryPoints: [`browser/${f}.js`], outfile: `${out}${f}.js` });
for (const [name, tuned] of [["solid", "false"], ["solid-tuned", "true"]]) {
  const define = { TUNED: tuned };
  await build({ ...browser, define, entryPoints: ["browser/solid.tsx"], outfile: `${out}${name}.js`, plugins: [solid("dom")] });
  await build({ ...all, define, entryPoints: ["browser/solid.server.ts"], outfile: `${out}${name}.server.mjs`, platform: "node", conditions: ["node"], plugins: [solid("ssr")] });
}
// The compiled output, to read.
writeFileSync(`${out}solid.compiled.txt`, (await babel.transformAsync(readFileSync("browser/solid.tsx", "utf8"), { filename: "solid.tsx", configFile: false, presets: [["babel-preset-solid", { generate: "dom", hydratable: true }], ["@babel/preset-typescript", {}]] })).code);
