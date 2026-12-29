// What threads give and cost in a browser (docs/internals/design/wasm-threads.md): particles.velt and
// tasks.velt built with --release for a browser with and without threads and for this machine, and run
// on 1, 2 and 4 workers, everything in turn, `RUNS` times over. Each program prints the median of its 15
// rounds; a row is the median of the runs. A module's start is from the page's call to the program's
// first statement, its fetch and compilation included.
//
//   node bench/wasm_threads/numbers.mjs <velt>          a release build of it, on a quiet machine
//
// Needs Playwright (VELT_PLAYWRIGHT: its directory); BROWSERS=chromium,firefox; CHROME: a Chrome to use
// for chromium; RUNS=5.
import { execFileSync } from "node:child_process";
import { mkdtempSync, copyFileSync, readFileSync, rmSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, extname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { gzipSync } from "node:zlib";

const velt = process.argv[2];
if (!velt) {
  console.error("usage: node numbers.mjs <velt>");
  process.exit(2);
}
const RUNS = Number(process.env.RUNS ?? 5);
const BROWSERS = (process.env.BROWSERS ?? "chromium,firefox").split(",");
const PROGRAMS = ["particles", "tasks"];
const WORKERS = [1, 2, 4];
const here = import.meta.dirname;
const dir = mkdtempSync(join(tmpdir(), "velt-numbers-"));
const run = (file, args, env = {}) =>
  execFileSync(file, args, { env: { ...process.env, ...env }, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });

for (const p of PROGRAMS) {
  const source = join(here, `${p}.velt`);
  const module = (target, name) => run(velt, ["build", "--release", "--target", target, source, "-o", join(dir, name)]);
  run(velt, ["build", "--release", source, "-o", join(dir, p)]);
  module("wasm32-unknown-unknown", `${p}-one.wasm`);
  module("wasm32-unknown-unknown-threads", `${p}-threads.wasm`);
}
copyFileSync(join(here, "page.html"), join(dir, "page.html"));

const types = { ".mjs": "text/javascript", ".wasm": "application/wasm", ".html": "text/html" };
const server = createServer((request, response) => {
  const name = basename(new URL(request.url, "http://localhost").pathname);
  response.setHeader("content-type", types[extname(name)] ?? "text/plain");
  response.setHeader("cross-origin-opener-policy", "same-origin");
  response.setHeader("cross-origin-embedder-policy", "require-corp");
  try {
    response.end(readFileSync(join(dir, name)));
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const { default: playwright } = await import(pathToFileURL(join(process.env.VELT_PLAYWRIGHT, "index.mjs")));

/** The rows' values by their names. */
const rows = new Map();
const sums = new Map();
const add = (row, value) => rows.set(row, [...(rows.get(row) ?? []), value]);
const took = (p, row, workers, text) => {
  const [, on, ms, sum] = /(\d+) workers: ([\d.]+) ms, sum ([\d.]+)/.exec(text) ?? [];
  if (!ms) throw new Error(`${row}: ${text}`);
  // A page that can't share memory runs the program on one worker, with the right sum.
  if (Number(on) !== workers) throw new Error(`${p}, ${row}: ran on ${on} workers, not ${workers}`);
  add(`${p} | ${row}`, Number(ms));
  if ((sums.get(p) ?? sum) !== sum) throw new Error(`${row}: sum ${sum}, not ${sums.get(p)}`);
  sums.set(p, sum);
};

for (let i = 0; i < RUNS; i++) {
  for (const p of PROGRAMS) {
    for (const n of WORKERS) took(p, `native | ${n}`, n, run(join(dir, p), [], { VELT_THREADS: String(n) }));
  }
  for (const name of BROWSERS) {
    const executablePath = name === "chromium" ? process.env.CHROME : undefined;
    const browser = await playwright[name].launch({ executablePath });
    const at = async (p, row, workers, query) => {
      const page = await browser.newPage();
      // To see the count refused: a page as in a browser that has none.
      if (process.env.WITHOUT_WAIT_ASYNC) await page.addInitScript(() => delete Atomics.waitAsync);
      await page.goto(`http://localhost:${server.address().port}/page.html?${query}`);
      await page.waitForFunction(() => window.result, null, { timeout: 120000 });
      const r = await page.evaluate(() => window.result);
      if (r.code !== 0) throw new Error(`${row}: ${r.error ?? r.out}`);
      took(p, row, workers, r.out);
      add(`${p} | ${row} | start`, Number(/^began (\d+)/.exec(r.out)[1]) - r.called);
      await page.close();
    };
    for (const p of PROGRAMS) {
      await at(p, `${name}, without threads | 1`, 1, `m=${p}-one.wasm&glue=velt_web.mjs`);
      for (const n of WORKERS) await at(p, `${name} | ${n}`, n, `m=${p}-threads.wasm&n=${n}`);
    }
    if (i === 0) console.log(`${name} ${browser.version()}`);
    await browser.close();
  }
}
server.close();

const median = (values) => values.toSorted((a, b) => a - b)[values.length >> 1];
console.log("\n| Program | Where | Workers | Median | Of the runs | Until `main` |\n|---|---|---|---|---|---|");
for (const [row, values] of rows) {
  if (row.endsWith("start")) continue;
  const start = rows.get(`${row} | start`);
  const range = `${Math.min(...values).toFixed(1)} to ${Math.max(...values).toFixed(1)}`;
  console.log(`| ${row} | ${median(values).toFixed(1)} ms | ${range} | ${start ? `${median(start).toFixed(0)} ms` : ""} |`);
}
console.log("\n| Program | Module | Bytes | gzip |\n|---|---|---|---|");
for (const p of PROGRAMS) {
  for (const kind of ["one", "threads"]) {
    const file = join(dir, `${p}-${kind}.wasm`);
    console.log(`| ${p} | ${kind} | ${statSync(file).size} | ${gzipSync(readFileSync(file)).length} |`);
  }
}
rmSync(dir, { recursive: true });
