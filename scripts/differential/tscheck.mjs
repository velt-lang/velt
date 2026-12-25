// usage: tscheck.mjs <outdir> <from> <to> : writes accepted programs as <seed>.mts; prints error histogram
import { createRequire } from "module"; import fs from "fs"; import { gen } from "./gen.mjs";
const ts = createRequire("/opt/node22/lib/node_modules/typescript/")("typescript");
const [,, dir, a, b, verbose] = process.argv; fs.mkdirSync(dir, { recursive: true });
const opts = { strict: true, target: ts.ScriptTarget.ES2022, lib: ["lib.esnext.d.ts", "lib.dom.d.ts"], types: [], module: ts.ModuleKind.ESNext, moduleDetection: ts.ModuleDetectionKind.Force, noEmit: true, skipLibCheck: true, useDefineForClassFields: true };
const cache = new Map(); const host = ts.createCompilerHost(opts); const og = host.getSourceFile.bind(host); const src = new Map();
host.getSourceFile = (f, l) => { if (src.has(f)) return ts.createSourceFile(f, src.get(f), l, true); if (!cache.has(f)) cache.set(f, og(f, l)); return cache.get(f); };
const oe = host.fileExists.bind(host); host.fileExists = (f) => src.has(f) || oe(f);
const hist = {}; let ok = 0, n = 0, prev;
for (let s = +a; s < +b; s += 50) { src.clear(); const names = []; for (let i = s; i < Math.min(s + 50, +b); i++) { let p; try { p = gen(i); } catch { continue; } if (p.length > 14000) continue; const f = `/v/${i}.mts`; src.set(f, p + "\nexport {};\n"); names.push(f); }
  const prog = ts.createProgram(names, opts, host, prev); prev = prog;
  for (const f of names) { n++; const sf = prog.getSourceFile(f); const ds = [...prog.getSyntacticDiagnostics(sf), ...prog.getSemanticDiagnostics(sf)]; if (!ds.length) { ok++; fs.writeFileSync(`${dir}/${f.slice(3, -4)}.velt`, src.get(f).replace(/\nexport \{\};\n$/, "")); } else { const d = ds[0]; const { line } = sf.getLineAndCharacterOfPosition(d.start); const m = "TS" + d.code; (hist[m] ??= [0, ts.flattenDiagnosticMessageText(d.messageText, " ").slice(0, 200), f.slice(3, -4) + ":" + (line + 1), sf.text.split("\n")[line].slice(0, 220)])[0]++; } } }
console.log(ok, "of", n); if (verbose) for (const [k, v] of Object.entries(hist).sort((x, y) => y[1][0] - x[1][0])) console.log(k, ...v.map((x) => "\n   " + x));
