import { deepStrictEqual, strictEqual } from "node:assert";
import { readFileSync } from "node:fs";
import { runVelt } from "./velt_web.mjs";

const module = new WebAssembly.Module(readFileSync(process.argv[2]));
for (const code of [0, 3]) {
  const lines = [];
  console.log = (line) => lines.push(["out", line]);
  console.error = (line) => lines.push(["err", line]);
  const imports = { page: { asked: () => code } };
  strictEqual(await runVelt(module, { imports }), code);
  deepStrictEqual(lines, [["out", "abc"], ["err", "err"]]);
}
