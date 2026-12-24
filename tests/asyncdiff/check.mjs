// node check.mjs <dir>: type checks <dir>/p*.ts with tsc strict, removes the refused ones, writes .mjs and .velt
import { createRequire } from "node:module"; import fs from "node:fs";
const ts = createRequire("/opt/node-tools/node_modules/")(process.env.TSC ?? "typescript");
const dir = process.argv[2]; const files = fs.readdirSync(dir).filter((f) => /^p\d+\.ts$/.test(f)).map((f) => `${dir}/${f}`);
const o = { strict: true, noUncheckedIndexedAccess: true, target: ts.ScriptTarget.ES2024, module: ts.ModuleKind.ESNext, moduleDetection: ts.ModuleDetectionKind.Force, noEmit: true, lib: ["lib.esnext.d.ts", "lib.dom.d.ts", "lib.dom.iterable.d.ts"], types: [], skipLibCheck: true };
const p = ts.createProgram(files, o); let bad = 0; const why = {};
for (const f of files) {
  const sf = p.getSourceFile(f); const d = [...p.getSyntacticDiagnostics(sf), ...p.getSemanticDiagnostics(sf)].filter((x) => x.category === 1);
  if (d.length) { bad++; const m = "TS" + d[0].code + " " + ts.flattenDiagnosticMessageText(d[0].messageText, " ").slice(0, 110); why[m] = (why[m] ?? 0) + 1; fs.renameSync(f, f + ".refused"); continue; }
  fs.writeFileSync(f.replace(/ts$/, "mjs"), ts.transpileModule(sf.text, { compilerOptions: { target: ts.ScriptTarget.ES2024, module: ts.ModuleKind.ESNext, moduleDetection: ts.ModuleDetectionKind.Force } }).outputText);
  fs.copyFileSync(f, f.replace(/ts$/, "velt"));
}
console.log(files.length, "programs, refused by tsc:", bad); for (const [k, v] of Object.entries(why).sort((a, b) => b[1] - a[1]).slice(0, 12)) console.log(v, k);
