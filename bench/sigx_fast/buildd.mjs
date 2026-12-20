// esbuild bundle of the diff test for Node 22 (sigx's walk only; velt/text shimmed)
const S = process.env.HOME + "/velt-build/s665";
const { build } = await import(process.env.HOME + "/velt/branches/s643-prev/bench/http/workers/sigx/node_modules/esbuild/lib/main.js");
await build({
  absWorkingDir: S + "/sx",
  entryPoints: ["experiments/velt-real/difftest.tsx"],
  outfile: S + "/difftest.mjs",
  tsconfig: "tsconfig.json",
  bundle: true, format: "esm", platform: "node", target: "node22",
  alias: { "velt/text": "./experiments/velt-real/velt-text-shim.ts" },
  conditions: ["production"], jsx: "automatic", jsxImportSource: "@sigx/runtime-core",
  define: { "process.env.NODE_ENV": '"production"', __DEV__: "false", __SIGX_VERSION__: '"1.0.2"' },
  logLevel: "error",
});
