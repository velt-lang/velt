// Runs programs of several threads in a browser and prints what each did:
//   node serve.mjs <a file of runs>
// A line of the file is one run: its module's path, the workers asked for, the page (see `PAGES`),
// and what the program is told by `asked()`, with tabs between.
//
// VELT_BROWSER names the browser: a Chrome or Chromium to start, or `chromium`, `firefox` or
// `webkit`, the ones tests/browsers pins through Playwright. It gets one address, whose page does
// one run, sends the result back and loads itself again for the next.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";

/** The longest a run may take: a program that waits for ever stops everything. */
const MOST_MS = 60_000;
/** The page of a run: `shared` has the headers threads need, `plain` has none of them, and `no-wait`
 * takes `Atomics.waitAsync` away. */
const PAGES = ["shared", "plain", "no-wait"];
const TYPES = { mjs: "text/javascript", wasm: "application/wasm" };

const runs = readFileSync(process.argv[2], "utf8").trimEnd().split("\n").map((line) => {
  const [module, workers, page, asked] = line.split("\t");
  if (!PAGES.includes(page)) throw new Error(`no page ${page}`);
  return { module, workers: Number(workers), page, asked: Number(asked) };
});
const name = (run) => `${basename(run.module, ".wasm")} on ${run.workers} workers, ${run.page}`;
let at = 0;
let soFar = "";
let timer;
const waits = () => {
  clearTimeout(timer);
  timer = setTimeout(() => end(`${name(runs[at])}: no answer after ${MOST_MS / 1000} s; it printed:\n${soFar}`), MOST_MS);
};

const server = createServer((request, response) => {
  const path = new URL(request.url, "http://localhost").pathname.slice(1);
  if (request.method === "POST") {
    let body = "";
    request.setEncoding("utf8");
    request.on("data", (text) => (body += text));
    request.on("end", () => {
      if (path === "so-far") {
        soFar = body;
        response.end();
        return;
      }
      soFar = "";
      const got = JSON.parse(body);
      console.log(`${name(runs[at])}, isolated ${got.isolated}: ${got.end}`);
      process.stdout.write(got.text);
      if (got.notes) process.stderr.write(got.notes);
      at++;
      const more = at < runs.length;
      if (more) waits();
      response.end(String(more));
      if (!more) response.on("close", () => end());
    });
    return;
  }
  const run = runs[at];
  if (run.page !== "plain") {
    response.setHeader("Cross-Origin-Opener-Policy", "same-origin");
    response.setHeader("Cross-Origin-Embedder-Policy", "require-corp");
  }
  // Another run's module has the same address.
  response.setHeader("Cache-Control", "no-store");
  if (path === "run") {
    response.end(JSON.stringify(run));
    return;
  }
  if (path === "") {
    response.setHeader("Content-Type", "text/html");
    response.end('<!doctype html><script type="module" src="page.mjs"></script>');
    return;
  }
  // The page's scripts are beside this one, the glue beside the module.
  const file = path === "program.wasm"
    ? run.module
    : join(path.startsWith("velt_") ? dirname(run.module) : import.meta.dirname, basename(path));
  try {
    const bytes = readFileSync(file);
    response.setHeader("Content-Type", TYPES[path.split(".").pop()] ?? "text/plain");
    response.end(bytes);
  } catch {
    response.statusCode = 404;
    response.end();
  }
});

let close = async () => {};
let over = false;
async function end(error) {
  if (over) return;
  over = true;
  clearTimeout(timer);
  if (error) console.log(error);
  await close();
  process.exit(error ? 1 : 0);
}

/** Starts the browser on `address`; what closes it again. */
async function open(address) {
  const browser = process.env.VELT_BROWSER;
  if (["chromium", "firefox", "webkit"].includes(browser)) {
    const playwright = await import(new URL("../../../../tests/browsers/node_modules/playwright/index.mjs", import.meta.url));
    const started = await playwright[browser].launch();
    console.error(`${browser} ${started.version()}`);
    const page = await started.newPage();
    page.on("pageerror", (error) => end(`the page: ${error}`));
    page.on("crash", () => end("the page crashed"));
    await page.goto(address);
    return () => started.close();
  }
  const profile = mkdtempSync(join(tmpdir(), "velt-browser-"));
  // Its sandbox needs rights a container or a CI machine may not give; it opens these pages only.
  const child = spawn(browser, ["--headless", "--no-sandbox", `--user-data-dir=${profile}`, address], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  let said = "";
  child.stderr.setEncoding("utf8").on("data", (text) => (said = (said + text).slice(-4000)));
  child.on("error", (error) => end(`the browser did not start: ${error.message}`));
  const gone = new Promise((resolve) => child.on("close", resolve));
  gone.then((code) => end(`the browser ended by itself, with exit code ${code}:\n${said}`));
  return async () => {
    child.kill();
    await gone;
    rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  };
}

server.listen(0, "127.0.0.1", async () => {
  waits();
  try {
    // `localhost` counts as a safe origin, without which no page is isolated.
    close = await open(`http://localhost:${server.address().port}/`);
  } catch (error) {
    end(`the browser did not start: ${error.message}`);
  }
});
