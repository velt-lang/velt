// node run.mjs <dir> [--release] [--jobs n] [names...]: compares velt with node, writes <dir>/res[.release].json
import { spawn } from "node:child_process"; import fs from "node:fs"; import path from "node:path";
const a = process.argv.slice(2); const dir = path.resolve(a.shift()); let rel = false, jobs = 4; const only = [];
while (a.length) { const x = a.shift(); if (x === "--release") rel = true; else if (x === "--jobs") jobs = +a.shift(); else only.push(x); }
const VELT = process.env.VELT ?? "/home/user/wt/target/debug/velt";
const env = { ...process.env, VELT_STD: process.env.VELT_STD ?? "/home/user/wt/base/std", VELT_HOME: process.env.VELT_HOME ?? "/home/user/wt/vh", ...(rel ? {} : { VELT_DEBUG_ALLOC: "1" }) };
const run = (cmd, args, ms, e) => new Promise((r) => { const t0 = Date.now(); const p = spawn(cmd, args, { env: e ?? process.env, detached: true, stdio: ["ignore", "pipe", "pipe"] }); let o = "", er = "", to = false; p.stdout.on("data", (d) => (o += d)); p.stderr.on("data", (d) => (er += d)); const t = setTimeout(() => { to = true; try { process.kill(-p.pid, "SIGKILL"); } catch {} }, ms); p.on("close", (code, sig) => { clearTimeout(t); r({ o, er, code: to ? "timeout" : (sig ?? code), ms: Date.now() - t0 }); }); });
const sorted = (s) => s.split("\n").sort().join("\n");
async function one(n) {
  const f = `${dir}/${n}`; const n1 = await run("node", [f + ".mjs"], 20000), n2 = await run("node", [f + ".mjs"], 20000);
  if (n1.o !== n2.o) return { n, k: "flaky" };
  const exe = `${f}.${rel ? "r" : "d"}.exe`;
  const b = await run(VELT, ["build", ...(rel ? ["--release"] : []), f + ".velt", "-o", exe], 120000, env);
  if (b.code !== 0) return { n, k: b.code === "timeout" ? "buildtimeout" : /internal compiler error|ICE|panicked|overflow/.test(b.er + b.o) || b.code !== 1 ? "ice" : "refused", er: (b.er + b.o).slice(0, 3000), bms: b.ms };
  let v, k; for (let i = 0; i < 4; i++) { v = await run(exe, [], 20000, env); const dbg = /velt debug-alloc:/.test(v.er); k = dbg ? "alloc" : v.o === n1.o && (v.code === 0) === (n1.code === 0) ? "ok" : v.code === "timeout" ? "hang" : typeof v.code === "string" || v.code > 100 ? "crash" : sorted(v.o) === sorted(n1.o) ? "order" : "value"; if (k === "ok" || k === "alloc") break; }
  if (k !== "ok") fs.appendFileSync(`${dir}/live.txt`, `${n} ${k}\n`); if (k === "ok") fs.rmSync(exe, { force: true });
  return { n, k, node: n1.o, velt: v.o, er: v.er.slice(0, 3000), code: v.code, ncode: n1.code, ner: n1.er.slice(0, 500), bms: b.ms };
}
const names = only.length ? only : fs.readdirSync(dir).filter((f) => /^p\d+\.velt$/.test(f)).map((f) => f.slice(0, -5));
const out = []; let i = 0; await Promise.all(Array.from({ length: jobs }, async () => { while (i < names.length) out.push(await one(names[i++])); }));
fs.writeFileSync(`${dir}/res${rel ? ".release" : ""}${only.length ? ".some" : ""}.json`, JSON.stringify(out, null, 1));
const by = {}; for (const r of out) (by[r.k] ??= []).push(r.n); for (const [k, v] of Object.entries(by)) console.log(k, v.length, k === "ok" ? "" : v.slice(0, 60).join(" "));
const why = {}; for (const r of out) if (r.k === "refused" || r.k === "ice") { const m = (r.er.match(/^.*(error|panicked|ICE).*$/m)?.[0] ?? r.er.slice(0, 150)).slice(0, 170).replace(/p\d+/g, "P"); (why[m] ??= []).push(r.n); }
for (const [m, v] of Object.entries(why).sort((a, b) => b[1].length - a[1].length).slice(0, 25)) console.log(v.length, m, v.slice(0, 4).join(" "));
