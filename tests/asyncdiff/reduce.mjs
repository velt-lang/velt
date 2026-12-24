// node reduce.mjs <file.ts> <kind value|crash|order|hang|alloc|ice> [--release] : cuts the program down while velt still differs from node the same way
import { createRequire } from "node:module"; import fs from "node:fs"; import path from "node:path"; import { spawn } from "node:child_process";
const ts = createRequire("/opt/node-tools/node_modules/")("typescript");
const [, , file, kind, ...o] = process.argv; const rel = o.includes("--release"); const errm = (o.find((x) => x.startsWith("--err=")) ?? "").slice(6);
const base = path.basename(file, ".ts"); const W = `/home/user/wt/fuzz/red/${base}`; fs.mkdirSync(W, { recursive: true });
const VELT = process.env.VELT ?? "/home/user/wt/target/debug/velt"; const env = { ...process.env, VELT_STD: process.env.VELT_STD ?? "/home/user/wt/base/std", VELT_HOME: process.env.VELT_HOME ?? "/home/user/wt/vh", VELT_DEBUG_ALLOC: "1", VELT_ZIG: "/root/.velt/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig" };
const run = (cmd, args, ms, e) => new Promise((r) => { const p = spawn(cmd, args, { env: e ?? process.env, detached: true, stdio: ["ignore", "pipe", "pipe"] }); let out = "", er = "", to = false; p.stdout.on("data", (d) => (out += d)); p.stderr.on("data", (d) => (er += d)); const t = setTimeout(() => { to = true; try { process.kill(-p.pid, "SIGKILL"); } catch {} }, ms); p.on("close", (code, sig) => { clearTimeout(t); r({ o: out, er, code: to ? "timeout" : (sig ?? code) }); }); });
const opts = { strict: true, noUncheckedIndexedAccess: true, target: ts.ScriptTarget.ES2024, module: ts.ModuleKind.ESNext, moduleDetection: ts.ModuleDetectionKind.Force, noEmit: true, lib: ["lib.esnext.d.ts", "lib.dom.d.ts", "lib.dom.iterable.d.ts"], types: [], skipLibCheck: true };
const host = ts.createCompilerHost(opts); const get = host.getSourceFile.bind(host); const cache = new Map(); let cur = ""; let old;
host.getSourceFile = (n, v) => { if (n === "x.ts") return ts.createSourceFile(n, cur, v, true); if (!cache.has(n)) cache.set(n, get(n, v)); return cache.get(n); }; const fe = host.fileExists.bind(host); host.fileExists = (n) => n === "x.ts" || fe(n); const rf = host.readFile.bind(host); host.readFile = (n) => n === "x.ts" ? cur : rf(n);
const typed = (s) => { cur = s; const p = ts.createProgram(["x.ts"], opts, host, old); old = p; const sf = p.getSourceFile("x.ts"); return p.getSyntacticDiagnostics(sf).length === 0 && p.getSemanticDiagnostics(sf).length === 0; };
const sorted = (s) => s.split("\n").sort().join("\n"); let id = 0;
async function test(s) {
  if (!typed(s)) return false; const n = `${W}/c${id++ % 64}_${process.pid}`;
  fs.writeFileSync(n + ".mjs", ts.transpileModule(s, { compilerOptions: { ...opts, noEmit: false } }).outputText); fs.writeFileSync(n + ".velt", s);
  const a = await run("node", [n + ".mjs"], 3000); if (a.code === "timeout") return false;
  const b = await run(VELT, ["build", ...(rel ? ["--release"] : []), n + ".velt", "-o", n + ".exe"], 60000, env);
  if (kind === "ice") return b.code !== 0 && /internal compiler error|ICE|panicked|overflow/.test(b.er + b.o) && (b.er + b.o).includes(errm);
  if (b.code !== 0) return false;
  let k; for (let i = 0; i < (kind === "order" || kind === "value" ? 2 : 1); i++) { const v = await run(n + ".exe", [], 3000, env); if (!v.er.includes(errm)) return false; k = /velt debug-alloc:/.test(v.er) ? "alloc" : v.o === a.o && (v.code === 0) === (a.code === 0) ? "ok" : v.code === "timeout" ? "hang" : typeof v.code === "string" || v.code > 100 ? "crash" : sorted(v.o) === sorted(a.o) ? "order" : "value"; if (k !== kind) return false; }
  const a2 = await run("node", [n + ".mjs"], 3000); return a2.o === a.o;
}
let src = fs.readFileSync(file, "utf8"); if (!(await test(src))) { console.log("not reproduced"); process.exit(1); }
function cands(s) {
  const sf = ts.createSourceFile("x.ts", s, opts.target, true); const out = []; const cut = (a, b, t = "") => out.push([b - a - t.length, s.slice(0, a) + t + s.slice(b)]);
  const v = (n) => {
    const a = n.getStart(sf), b = n.getEnd();
    if (ts.isStatement(n) && !ts.isBlock(n) || ts.isBlock(n) && ts.isBlock(n.parent)) { cut(a, b); }
    if (ts.isBlock(n) && n.statements.length > 1) cut(a, b, "{}");
    if (ts.isTryStatement(n)) { cut(a, b, n.tryBlock.getText(sf)); if (n.finallyBlock && n.catchClause) { cut(n.catchClause.end, b); cut(n.catchClause.pos, n.catchClause.end, " "); } }
    if (ts.isIfStatement(n)) { cut(a, b, n.thenStatement.getText(sf)); if (n.elseStatement) { cut(a, b, n.elseStatement.getText(sf)); cut(n.thenStatement.end, b); } }
    if (ts.isIterationStatement(n, false) || ts.isLabeledStatement(n)) cut(a, b, n.statement.getText(sf));
    if (ts.isClassElement(n) || ts.isTypeElement(n)) cut(a, b);
    if (ts.isExpression(n) && b - a > 1) {
      const subs = []; const g = (m, d) => { ts.forEachChild(m, (c) => { if (ts.isExpression(c) && !ts.isIdentifier(c) || ts.isIdentifier(c) && ts.isExpression(n) && !ts.isPropertyAccessExpression(c.parent)) subs.push(c.getText(sf)); if (d < 2 && !ts.isFunctionLike(c)) g(c, d + 1); }); }; if (!ts.isLiteralExpression(n) && !ts.isFunctionLike(n)) g(n, 0);
      for (const t of new Set(subs)) if (t.length < b - a) cut(a, b, t.startsWith("{") ? `(${t})` : t);
      if (b - a > 4 && !ts.isFunctionLike(n)) for (const t of ["1", '"a"', "true", "null", "Promise.resolve(1)"]) if (t.length < b - a) cut(a, b, t);
      if (ts.isArrayLiteralExpression(n) || ts.isCallExpression(n)) { const es = n.elements ?? n.arguments; es.forEach((e, i) => { cut(i ? es[i - 1].end : e.pos, i ? e.end : es[1]?.pos ?? e.end); }); }
      if (ts.isArrowFunction(n) && ts.isBlock(n.body) && n.body.statements.length === 1 && ts.isReturnStatement(n.body.statements[0]) && n.body.statements[0].expression) cut(n.body.getStart(sf), n.body.end, `(${n.body.statements[0].expression.getText(sf)})`);
    }
    if (ts.isTypeReferenceNode(n) || ts.isTypeLiteralNode(n) || ts.isUnionTypeNode(n) || ts.isTupleTypeNode(n) || ts.isArrayTypeNode(n)) { if (n.getText(sf) !== "number") cut(a, b, "number"); }
    if (ts.isCallExpression(n) && n.typeArguments) cut(n.typeArguments.pos - 1, n.typeArguments.end + 1);
    ts.forEachChild(n, v);
  }; ts.forEachChild(sf, v);
  const seen = new Set(); return out.filter(([d, t]) => (d > 0 || t.length <= s.length) && t !== s && !seen.has(t) && seen.add(t)).sort((x, y) => y[0] - x[0]).map((x) => x[1]);
}
const J = +(process.env.J ?? 4), end = Date.now() + 1000 * +(process.env.T ?? 240); let again = true;
while (again && Date.now() < end) { again = false; let floor = Infinity;
  for (;;) { const cs = cands(src).filter((t) => src.length - t.length <= floor); let hit = null, i = 0; await Promise.all(Array.from({ length: J }, async () => { while (hit === null && i < cs.length && Date.now() < end) { const j = i++; if (await test(cs[j]) && (hit === null || j < hit)) hit = j; } })); if (hit === null) break; floor = src.length - cs[hit].length; src = cs[hit]; again = true; fs.writeFileSync(`${W}.ts`, src); } }
fs.writeFileSync(`${W}.ts`, src); fs.rmSync(W, { recursive: true, force: true }); console.log(`---- ${base} ${again ? "(out of time)" : ""}\n${src.replace(/\n\s*\n/g, "\n")}`);
