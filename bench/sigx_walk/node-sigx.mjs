import { build } from "<dir with esbuild>/node_modules/esbuild/lib/main.js";
const [,, kit, entry, out] = process.argv;
const P = kit + "/packages/";
await build({ absWorkingDir: kit, entryPoints: [entry], bundle: true, format: "esm", platform: "node", outfile: out, target: "node22", jsx: "automatic", jsxImportSource: "@sigx/runtime-core",
  define: { __DEV__: "false", __SIGX_VERSION__: '"1.1.5"', "process.env.NODE_ENV": '"production"' }, logLevel: "warning",
  plugins: [{ name: "src", setup(b) { const map = (a) => { if (a === "sigx") return "sigx/src/index"; if (a === "sigx/jsx-runtime") return "runtime-core/src/jsx-runtime"; if (a === "sigx/internals") return "sigx/src/internals"; const m = /^@sigx\/([^/]+)(?:\/(.*))?$/.exec(a); return m && m[1] + "/src/" + (m[2] ?? "index"); };
    b.onResolve({ filter: /^velt\/fs$/ }, () => ({ path: "node:fs", external: true })); b.onResolve({ filter: /^@?sigx/ }, async (a) => { const t = map(a.path); for (const e of [".ts", ".tsx", "/index.ts"]) { const r = await b.resolve("./" + t + e, { resolveDir: P, kind: a.kind }); if (!r.errors.length) return r; } }); } }] });
