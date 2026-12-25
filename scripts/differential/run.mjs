// usage: run.mjs <dir> <modes> <jobs> [from to]
import fs from "fs"; import { node, velt, verdict, firstDiff } from "./lib.mjs";
const [,, dir, modes, jobs, from = 0, to = 1e9] = process.argv; const w = dir + "/w"; fs.mkdirSync(w, { recursive: true }); const log = dir + "/results.txt"; const done = new Set(fs.existsSync(log) ? fs.readFileSync(log, "utf8").split("\n").map((l) => l.split("\t").slice(0, 2).join()) : []);
const q = []; for (const f of fs.readdirSync(dir).filter((f) => /^\d+\.velt$/.test(f)).map((f) => parseInt(f)).filter((n) => n >= +from && n < +to).sort((a, b) => a - b)) q.push(f);
const stop = Date.now() + (+(process.env.SECS ?? 100)) * 1000; let cnt = 0;
await Promise.all(Array.from({ length: +jobs }, async () => { while (q.length && Date.now() < stop) { const n = q.shift(); const ms = modes.split(",").filter((m) => !done.has(`${n},${m}`)); if (!ms.length) continue; const src = fs.readFileSync(`${dir}/${n}.velt`, "utf8"); const nd = await node(src, w, n); if (nd.code === "timeout") continue;
  for (const m of ms) { const v = await velt(src, w, n, m); const r = verdict(nd, v); fs.appendFileSync(log, `${n}\t${m}\t${r}${r === "MISMATCH" ? "\t" + firstDiff(nd.o, v.o) : ""}\n`); cnt++; if (/^reject/.test(r)) break; } } }));
console.log("ran", cnt, "left", q.length);
