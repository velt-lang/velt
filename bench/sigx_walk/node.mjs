import { build } from "../esb/node_modules/esbuild/lib/main.js";
await build({ entryPoints: [process.argv[2]], bundle: true, format: "esm", platform: "node", target: "node22", outfile: process.argv[3], logLevel: "error",
 plugins: [{ name: "v", setup(b) { b.onResolve({ filter: /^velt\/fs$/ }, () => ({ path: "node:fs", external: true })); b.onResolve({ filter: /escape\.ts$/ }, (a) => ({ path: a.resolveDir + "/escape.node.ts" })); } }] });
