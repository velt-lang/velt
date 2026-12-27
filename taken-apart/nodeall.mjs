// nodeall.mjs <dir>: Node's output of each program, eight at a time
import { readdirSync, writeFileSync } from "node:fs"; import { execFile } from "node:child_process";
const d = process.argv[2]; const todo = readdirSync(d).filter((f) => f.endsWith(".mts")).sort(); let bad = 0;
async function w() { for (;;) { const f = todo.shift(); if (!f) return; await new Promise((r) => execFile("node", ["--no-warnings", "--experimental-transform-types", d + "/" + f], { timeout: 20000 }, (e, o, x) => { writeFileSync(d + "/" + f.replace(".mts", ".node"), e ? "ERR " + x : o); if (e) bad++; r(); })); } }
await Promise.all(Array.from({ length: 6 }, w)); console.log("node errors", bad);
