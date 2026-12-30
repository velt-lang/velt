// node run.mjs [seconds per mode]: the ends of hammer.mjs, 12 at a time; needs node alone.
import { spawn } from "node:child_process";
const seconds = Number(process.argv[2] ?? 300);
const here = import.meta.dirname;
for (const [mode, rounds] of [["exit", 1], ["wait", 30], ["late", 1]]) {
  const codes = new Map(); let shown = 0; const until = Date.now() + seconds * 1000;
  const one = () => new Promise((done) => {
    const c = spawn(process.execPath, ["hammer.mjs", "velt_threads.mjs", "atomic.wasm", "6", String(rounds), mode], { cwd: here });
    let said = ""; for (const s of [c.stdout, c.stderr]) s.on("data", (d) => (said += d));
    c.on("close", (code, signal) => {
      const key = String(code ?? signal) + (said ? " with output" : ""); codes.set(key, (codes.get(key) ?? 0) + 1);
      if (key !== "0" && shown++ < 3) console.log(`RED ${mode}: ${key}\n${said.slice(0, 1500)}`);
      done();
    });
  });
  await Promise.all(Array.from({ length: 12 }, async () => { while (Date.now() < until) await one(); }));
  console.log(`COUNT ${mode} (${rounds} rounds of 6 workers each): ${[...codes].map(([k, n]) => `${n} x ${k}`).join(", ")}`);
}
