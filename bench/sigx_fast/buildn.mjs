// esbuild bundle of the Node twin of the #379 prototype driver (unchanged sigx, main3n.ts)
const S = process.env.HOME + "/velt-build/s665";
const { build } = await import(process.env.HOME + "/velt/branches/s643-prev/bench/http/workers/sigx/node_modules/esbuild/lib/main.js");
await build({
  absWorkingDir: S + "/sxn",
  entryPoints: ["experiments/velt-real/main3n.ts"],
  outfile: S + "/main3n.mjs",
  tsconfig: "tsconfig.json",
  bundle: true, format: "esm", platform: "node", target: "node22",
  conditions: ["production"], jsx: "automatic", jsxImportSource: "@sigx/runtime-core",
  define: { "process.env.NODE_ENV": '"production"', __DEV__: "false", __SIGX_VERSION__: '"1.0.2"' },
  logLevel: "warning",
});
