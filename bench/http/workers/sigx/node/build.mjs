// Bundles src/render.tsx for Node and Bun as a production SSR build does (Vite resolves sigx's
// "production" export condition for `vite build --ssr`): JSX through sigx's automatic runtime.
import { build } from "esbuild";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
await build({
  absWorkingDir: root,
  entryPoints: ["src/render.tsx"],
  outfile: "dist/render.mjs",
  bundle: true,
  format: "esm",
  platform: "node",
  target: "node22",
  conditions: ["production"],
  jsx: "automatic",
  jsxImportSource: "@sigx/runtime-core",
  define: { "process.env.NODE_ENV": '"production"' },
  logLevel: "warning",
});
