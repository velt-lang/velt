import fs from "node:fs"; import { execFileSync } from "node:child_process";
const [, , f, ...ks] = process.argv; const only = ks.filter((k) => /^p\d/.test(k));
for (const r of JSON.parse(fs.readFileSync(f))) { if (["ok", "refused", "flaky"].includes(r.k)) continue; if (ks.length && !ks.includes(r.k) && !ks.includes(r.n)) continue;
  console.log("=====", r.n, r.k, r.code, r.ncode); if (r.er) console.log("ERR", r.er.slice(0, 500));
  if (r.node !== undefined) { fs.writeFileSync("/tmp/n.txt", r.node); fs.writeFileSync("/tmp/v.txt", r.velt); try { execFileSync("diff", ["-U1", "/tmp/n.txt", "/tmp/v.txt"]); } catch (e) { console.log(e.stdout.toString().split("\n").slice(2, 22).map((l) => l.slice(0, 200)).join("\n")); } } }
