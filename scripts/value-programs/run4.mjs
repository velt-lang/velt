// node run.mjs <from> <to> <outdir> [modes] [jobs]   compares statement by statement
import { spawn } from "node:child_process"; import { writeFileSync, mkdirSync, readFileSync, appendFileSync, rmSync } from "node:fs";
import { createRequire } from "node:module"; const ts = createRequire("/opt/node22/lib/node_modules/")("typescript");
const { program, gen } = await import(process.env.GEN ?? "./gen.mjs");
const [from, to, dir, modes = "debug,release", jobs = "4"] = process.argv.slice(2);
const VELT = process.env.VELT ?? "velt"; mkdirSync(dir, { recursive: true });
process.env.VELT_BUILD_CACHE ??= 'on';
const TZS = ["UTC", "America/New_York", "Asia/Kolkata", "Europe/London", "Pacific/Apia"];
function sh(cmd, args, env, ms) { return new Promise((res) => { const c = spawn(cmd, args, { env: { ...process.env, ...env }, detached: true }); let o = "", e = ""; let to_ = false; const t = setTimeout(() => { to_ = true; try { process.kill(-c.pid, "SIGKILL"); } catch {} }, ms); c.stdout.setEncoding("utf8"); c.stderr.setEncoding("utf8"); c.stdout.on("data", (d) => o.length < 4e6 && (o += d)); c.stderr.on("data", (d) => e.length < 1e6 && (e += d)); c.on("close", (code, sig) => { clearTimeout(t); res({ o, e, code, sig, to: to_ }); }); }); }
const parse = (o) => { const m = new Map(); let cur = -1; for (const l of o.replace(/\n$/, "").split("\n")) { const q = /^#(\d+) (.*)$/s.exec(l) ?? /^(\d+) (.*)$/s.exec(l); if (q) { cur = +q[1]; m.set(cur, (m.has(cur) ? m.get(cur) + "\n" : "") + q[2]); } else if (cur >= 0) m.set(cur, m.get(cur) + "\n" + l); } return m; };
let next = +from; const st = { programs: 0, stmts: 0, diffs: 0, rejects: 0, stops: 0, tsbad: 0 };
const log = (x) => appendFileSync(`${dir}/diffs.jsonl`, JSON.stringify(x) + "\n");
async function one(seed) {
  const TZ = TZS[seed % 5], src = gen(seed), skip = new Set(); const f = `${dir}/p${seed}.ts`;
  writeFileSync(f, program(seed) + "export {};\n");
  const js = `${dir}/n${seed}.mjs`; writeFileSync(js, ts.transpileModule(program(seed), { compilerOptions: { target: "es2022", module: "esnext" } }).outputText);
  const n = await sh("node", ["--no-warnings", js], { TZ }, 20000);
  if (n.code !== 0) { log({ seed, kind: "node", e: n.e.slice(0, 500) }); return; }
  const want = parse(n.o); st.programs++; st.stmts += src.src.length;
  for (const mode of modes.split(",")) {
    let r, bin = `${dir}/b${seed}.${mode}`;
    for (let tries = 0; tries < 12; tries++) {
      const v = `${dir}/v${seed}.ts`; const text = program(seed, skip).replaceAll("node:", "velt/") + "export {};\n"; writeFileSync(v, text);
      r = await sh(VELT, ["build", ...(mode === "release" ? ["--release"] : []), v, "-o", bin], {}, 180000);
      if (r.code === 0) break;
      const all = r.e + r.o; const lines = text.split("\n"); const hit = new Set();
      for (const m of all.matchAll(/v\d+\.ts:(\d+):\d+/g)) { for (let k = +m[1] - 1; k >= 0; k--) { const q = /^\/\/ #(\d+)/.exec(lines[k]); if (q) { hit.add(+q[1]); break; } } }
      log({ seed, mode, kind: r.to ? "build-timeout" : /internal compiler|ICE/.test(all) ? "ICE" : "reject", ids: [...hit], e: all.slice(0, 1500), src: [...hit].slice(0, 3).map((i) => src.src[i]) }); st.rejects += hit.size;
      if (!hit.size) return; for (const h of hit) skip.add(h);
    }
    if (r.code !== 0) return;
    // a stopped program: drop the statement it stopped in and run the rest
    const local = new Set(skip);
    for (let k = 0; k < 4; k++) {
      r = await sh(bin, [], { TZ, ...(mode === "debug" ? { VELT_DEBUG_ALLOC: "1" } : {}) }, 30000);
      const got = parse(r.o); const order = src.src.map((_, i) => i).filter((i) => !local.has(i)); let stop = -1;
      if (r.code !== 0) { stop = order.find((i) => !got.has(i)) ?? -2; st.stops++; log({ seed, mode, TZ, kind: "stop", id: stop, code: r.code, sig: r.sig, to: r.to, e: r.e.slice(0, 600), src: src.src[stop], want: want.get(stop) }); }
      for (const i of order) { if (got.has(i) && got.get(i) !== want.get(i)) { st.diffs++; log({ seed, mode, TZ, kind: "diff", id: i, src: src.src[i], head: src.head, want: want.get(i)?.slice(0, 1500), got: got.get(i).slice(0, 1500) }); local.add(i); } else if (got.has(i)) { if (r.code !== 0) local.add(i); } else if (r.code === 0) { log({ seed, mode, kind: "missing", id: i, src: src.src[i], want: want.get(i) }); } }
      if (r.code === 0 || stop < 0) break; local.add(stop); order.length = 0;
      const v = `${dir}/v${seed}.ts`; writeFileSync(v, program(seed, local).replaceAll("node:", "velt/") + "export {};\n"); const b = await sh(VELT, ["build", ...(mode === "release" ? ["--release"] : []), v, "-o", bin], {}, 180000); if (b.code !== 0) break;
    }
    rmSync(bin, { force: true });
  }
  rmSync(`${dir}/v${seed}.ts`, { force: true });
}
await Promise.all(Array.from({ length: +jobs }, async () => { while (next < +to) { const s = next++; try { await one(s); } catch (e) { log({ seed: s, kind: "harness", e: String(e) }); } } }));
console.log(JSON.stringify(st));
