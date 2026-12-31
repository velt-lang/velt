import { createRequire } from "node:module";
import { gzipSync } from "node:zlib";
import { readFileSync } from "node:fs";
import { blocks } from "../../b/transform.mjs";
const { build } = createRequire(new URL("../node/", import.meta.url))("esbuild");
const at = (p) => new URL(p, import.meta.url).pathname;
const common = { bundle: true, minify: process.argv[2] !== "names", format: "esm", target: "es2022", define: { __DEV__: "false", "process.env.NODE_ENV": '"production"' }, logLevel: "warning", nodePaths: [at("../node/node_modules")] };
const done = (m) => { const js = readFileSync(at(`../../out/browser/${m}.js`)); console.log(m, js.length, "bytes,", gzipSync(js, { level: 9 }).length, "gzip"); };
await build({ ...common, entryPoints: [at("a.tsx")], outfile: at("../../out/browser/a.js"), jsx: "automatic", jsxImportSource: "ui", alias: { "ui/jsx-runtime": at("../../ui/browser/jsx-runtime.ts"), ui: at("../../ui/browser/index.ts") } }); done("a");
for (const m of ["b", "b_two"]) { await build({ ...common, entryPoints: [at(`${m}.tsx`)], outfile: at(`../../out/browser/${m}.js`), plugins: [blocks], alias: { "ui/block": at("../../b/ui/browser/core/block.ts"), ui: at("../../b/ui/browser/index.ts") } }); done(m); }
await build({ ...common, entryPoints: [at("sigx.tsx")], outfile: at("../../out/browser/sigx.js"), jsx: "automatic", jsxImportSource: "sigx", conditions: ["production"] }); done("sigx");
