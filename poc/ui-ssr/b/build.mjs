// The browser's script of a model-B page. usage: node build.mjs <entry> <out> [dev]
import { createRequire } from "node:module";
import { gzipSync } from "node:zlib";
import { readFileSync } from "node:fs";
import { blocks } from "./transform.mjs";
const { build } = createRequire(new URL("../bench/node/", import.meta.url))("esbuild");
const here = (p) => new URL(p, import.meta.url).pathname;
const [entry, outfile, dev] = process.argv.slice(2);
await build({ entryPoints: [entry], outfile, bundle: true, minify: true, format: "esm", target: "es2022", logLevel: "warning", define: { __DEV__: dev ? "true" : "false" }, plugins: [blocks], alias: { "ui/block": here("ui/browser/core/block.ts"), ui: here("ui/browser/index.ts"), core: here("ui/browser/index.ts"), shared: here("shared/src/lib.tsx") } });
const js = readFileSync(outfile);
console.log(`${outfile} ${js.length} bytes, ${gzipSync(js, { level: 9 }).length} gzip`);
