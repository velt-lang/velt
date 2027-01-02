// Runs the build in a directory as its page does, and prints what the page heard:
//   node drive.mjs <directory>              in node
//   node drive.mjs <directory> <browser>    in that Chrome or Chromium, on an isolated page and on another
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const dir = resolve(process.argv[2]);
const browser = process.argv[3];
if (!browser) {
  const { runAll } = await import(pathToFileURL(join(dir, "entry.mjs")));
  console.log(await runAll(await WebAssembly.compile(readFileSync(join(dir, "program.wasm")))));
  process.exit(0);
}

const PAGE = `<!doctype html><script type="module">
import { runAll } from "./entry.mjs";
const module = await WebAssembly.compileStreaming(fetch("./program.wasm"));
const said = await runAll(module).catch((e) => "failed: " + e);
await fetch("./said", { method: "POST", body: said });
</script>`;
for (const isolated of [true, false]) {
  let heard;
  const said = new Promise((r) => (heard = r));
  const server = createServer((request, response) => {
    const path = new URL(request.url, "http://localhost").pathname.slice(1);
    if (request.method === "POST") {
      let body = "";
      request.setEncoding("utf8").on("data", (t) => (body += t)).on("end", () => {
        response.end();
        heard(body);
      });
      return;
    }
    if (isolated) {
      response.setHeader("Cross-Origin-Opener-Policy", "same-origin");
      response.setHeader("Cross-Origin-Embedder-Policy", "require-corp");
    }
    const type = path === "" ? "text/html" : path.endsWith(".wasm") ? "application/wasm" : "text/javascript";
    response.setHeader("Content-Type", type);
    try {
      response.end(path === "" ? PAGE : readFileSync(join(dir, path)));
    } catch {
      response.statusCode = 404;
      response.end();
    }
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const profile = mkdtempSync(join(tmpdir(), "velt-browser-"));
  const address = `http://localhost:${server.address().port}/`;
  const child = spawn(browser, ["--headless", "--no-sandbox", `--user-data-dir=${profile}`, address], { stdio: "ignore" });
  const gone = new Promise((r) => child.on("close", r));
  const late = setTimeout(() => heard("no answer after a minute"), 60_000);
  const text = await Promise.race([said, gone.then(() => "the browser ended by itself")]);
  clearTimeout(late);
  console.log(`isolated ${isolated}\n${text}`);
  child.kill();
  await gone;
  server.close();
  server.closeAllConnections();
  // The browser's helper processes may write there a moment longer.
  for (let tries = 50; ; tries--) {
    try {
      rmSync(profile, { recursive: true, force: true });
      break;
    } catch (e) {
      if (tries === 0) throw e;
      await new Promise((r) => setTimeout(r, 200));
    }
  }
}
