import { spawnSync } from "node:child_process"; import { writeFileSync } from "node:fs";
const [gen, seed, want] = [process.argv[2], +process.argv[3], +process.argv[4]]; const m = await import(gen);
const total = m.gen(seed).src.length; const VELT = process.env.VELT;
const out = (sk) => { writeFileSync("gc/bi.velt", m.program(seed, new Set(sk)) + "export {};\n"); const r = spawnSync(VELT, ["run", "gc/bi.velt"], { encoding: "utf8", timeout: 100000 }); return r.stdout.split("\n").find((l) => l.startsWith(`#${want} `)); };
const bad = out([]); console.log("bad:", bad?.slice(-120));
let skip = []; const alone = out([...Array(total).keys()].filter((i) => i !== want)); console.log("alone same as bad:", alone === bad);
for (let i = 0; i < total; i++) { if (i === want) continue; const t = [...skip, i]; if (out(t) === bad) skip = t; }
console.log("needed:", [...Array(total).keys()].filter((i) => !skip.includes(i))); out(skip);
