// The Node twin of tests/golden/lang/jsx_sigx_precompile_equals_generic.velt: bundles the golden with
// esbuild's automatic JSX transform (what `tsc` with "jsx": "react-jsx" emits: every element a
// `jsx()` call, nothing precompiled) and runs it. Its output equals the golden's .out except the
// lines with `calls:` (Node calls `jsx()` for every element).
//
// usage: node bench/sigx_precompile/twin.mjs <esbuild main.js>
//   e.g. a sigx checkout's node_modules/.pnpm/esbuild@0.25.12/node_modules/esbuild/lib/main.js
import { pathToFileURL, fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { tmpdir } from "node:os";
import { rmSync } from "node:fs";

const { build } = await import(pathToFileURL(process.argv[2]).href);
const golden = join(dirname(fileURLToPath(import.meta.url)), "../../tests/golden/lang");
const out = join(tmpdir(), `jsx_sigx_twin_${process.pid}.mjs`);
await build({
  absWorkingDir: golden,
  entryPoints: ["jsx_sigx_precompile_equals_generic.velt"],
  bundle: true,
  format: "esm",
  platform: "node",
  outfile: out,
  loader: { ".velt": "tsx" },
  resolveExtensions: [".velt", ".ts", ".tsx", ".js"],
  jsx: "automatic",
  logLevel: "warning",
});
try {
  await import(pathToFileURL(out).href);
} finally {
  rmSync(out);
}
