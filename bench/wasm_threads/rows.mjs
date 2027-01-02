// The rows of WebAssembly programs on several threads in real browsers
// (docs/internals/design/wasm-threads.md): serves a directory with the two headers that isolate a
// page, runs a module in it with each number of workers, and prints what the program printed.
//
//   velt build --release --target wasm32-unknown-unknown-threads bench/wasm_threads/mandelbrot.velt -o <dir>/mandelbrot.wasm
//   cp bench/wasm_threads/page.html <dir>
//   node bench/wasm_threads/rows.mjs <dir> mandelbrot.wasm <runs> <workers>...
//
// HOST=<file>.mjs: the host functions, a file of <dir> (pictures.velt's: pictures_host.mjs).
// BROWSER=firefox or webkit for another browser than Chromium; ISOLATED=0 leaves the headers out.
// Needs Playwright (NODE_PATH, where it is installed globally) with that browser.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { basename, extname, join } from "node:path";

const [dir, module, runs, ...workers] = process.argv.slice(2);
if (!workers.length) {
  console.error("usage: node rows.mjs <dir> <module.wasm> <runs> <workers>...");
  process.exit(2);
}
const types = { ".mjs": "text/javascript", ".wasm": "application/wasm", ".html": "text/html" };
const server = createServer(async (request, response) => {
  // One directory, no path of its own: the name alone.
  const name = basename(new URL(request.url, "http://localhost").pathname);
  const body = await readFile(join(dir, name)).catch(() => null);
  if (body === null) return response.writeHead(404).end();
  const headers = { "content-type": types[extname(name)] ?? "application/octet-stream" };
  if (process.env.ISOLATED !== "0") {
    headers["cross-origin-opener-policy"] = "same-origin";
    headers["cross-origin-embedder-policy"] = "require-corp";
  }
  response.writeHead(200, headers).end(body);
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const playwright = createRequire(import.meta.url)("playwright");
const browser = await playwright[process.env.BROWSER ?? "chromium"].launch();
const host = process.env.HOST ? `&host=${process.env.HOST}` : "";
let failed = false;
for (let run = 0; run < Number(runs); run++) {
  for (const n of workers) {
    const page = await browser.newPage();
    page.on("pageerror", (e) => console.log("page error:", String(e)));
    await page.goto(`http://localhost:${server.address().port}/page.html?m=${module}&n=${n}${host}`);
    // A page that hangs is a row too.
    await page.waitForFunction(() => window.result, null, { timeout: 60000 }).catch(() => {});
    const r = await page.evaluate(() => window.result ?? { error: "no end within a minute" });
    failed ||= r.code !== 0;
    console.log(`asked ${n}, isolated ${r.isolated}: ${(r.out ?? "").trim()} (page ${r.ms} ms, code ${r.code ?? r.error})`);
    await page.close();
  }
}
await browser.close();
server.close();
process.exitCode = failed ? 1 : 0;
