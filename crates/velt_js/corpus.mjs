// The writer held against TypeScript's own `transpileModule` on any files:
//   cargo build -p velt_js --example written
//   node crates/velt_js/corpus.mjs <typescript's folder> <file>…
// TypeScript prints both its own result and the writer's again, so only what they say is
// compared, and the writer must keep the number of lines. SMALL=1 takes the writer's small form
// (`How::small`), which keeps no lines. Files Velt's parser refuses are counted
// apart (WHY=1 says why). Known to differ and not to be mended: TypeScript flattens
// `{...{ a: 1 }}` in TSX and takes `createElement` for a `key` after a spread, writes an enum as
// a function, and doesn't know Velt's `throws`, `weak` and `declare c`.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const [folder, ...files] = process.argv.slice(2);
const ts = createRequire(import.meta.url)(folder);
const writer = process.env.WRITER ?? fileURLToPath(new URL("../../target/debug/examples/written", import.meta.url));

function print(text, name) {
  const compilerOptions = {
    target: ts.ScriptTarget.ESNext,
    module: ts.ModuleKind.ESNext,
    jsx: ts.JsxEmit.ReactJSX,
    jsxImportSource: "ui",
    removeComments: true,
    useDefineForClassFields: true,
    verbatimModuleSyntax: name.endsWith(".js"),
  };
  return ts.transpileModule(text, { fileName: name, compilerOptions }).outputText
    .replace(/_?_(jsxs?|Fragment)\b/g, "$1")
    .replace(/"(\w+)":/g, "$1:")
    .replace(/^import \{[^}]*\} from "[^"]*jsx-runtime";$|^"use strict";$|^export \{\s*\};$/gm, "")
    .replace(/\\u[0-9a-fA-F]{4}/g, (c) => JSON.parse(`"${c}"`))
    .replace(/[;\s,()]+/g, "");
}

const small = process.env.SMALL ? ["--small"] : [];
const counts = { same: 0, differs: 0, refused: 0 };
const bytes = { source: 0, written: 0 };
for (const file of files) {
  const source = readFileSync(file, "utf8");
  let ours;
  try {
    ours = execFileSync(writer, [...small, "ui/jsx-runtime", file], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], maxBuffer: 1 << 28 });
  } catch (e) {
    counts.refused++;
    if (process.env.WHY) console.log("refused", file, String(e.stderr).split("\n")[0]);
    continue;
  }
  const a = print(source, file.replace(/\.velt$/, ".tsx"));
  const b = print(ours, "written.js");
  bytes.source += Buffer.byteLength(source);
  bytes.written += Buffer.byteLength(ours);
  const lines = small.length > 0 || source.split("\n").length === ours.split("\n").length;
  if (a === b && lines) {
    counts.same++;
    continue;
  }
  counts.differs++;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  const near = (t) => t.slice(Math.max(0, i - 40), i + 60);
  console.log(`differs ${file}${lines ? "" : " (lines)"}\n  tsc:  ${near(a)}\n  ours: ${near(b)}`);
}
console.log(counts, bytes);
