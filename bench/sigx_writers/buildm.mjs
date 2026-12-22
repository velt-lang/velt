// esbuild bundle of the rows driver (main.ts) for Node 22 (walk only; velt/text and velt/fs shimmed).
const K = process.env.HOME + "/velt-build/s704/kit";
const { build } = await import(process.env.HOME + "/velt-build/s704/sigx/node_modules/.pnpm/esbuild@0.25.12/node_modules/esbuild/lib/main.js");
await build({
  absWorkingDir: K,
  entryPoints: ["experiments/velt-fast/main.ts"],
  outfile: process.env.HOME + "/velt-build/s704/rows/main.mjs",
  tsconfig: "tsconfig.json",
  bundle: true, format: "esm", platform: "node", target: "node22",
  alias: { "velt/text": "./experiments/velt-fast/velt-text-shim.ts", "velt/fs": "./experiments/velt-fast/velt-fs-shim.ts" },
  conditions: ["production"], jsx: "automatic", jsxImportSource: "@sigx/runtime-core",
  define: { "process.env.NODE_ENV": '"production"', __DEV__: "false", __SIGX_VERSION__: '"1.0.2"' },
  logLevel: "error",
});
