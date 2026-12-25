// Compiles printed WGSL with Chromium's WebGPU, whose compiler (Tint) is stricter than naga: it reads
// `f(a < b, c > d)` as the specification does, as a template list. Needs playwright and its Chromium;
// SwiftShader stands in for a graphics card.
//
//     node tint.mjs jobs.txt ../../tests/golden/std/gpu_*.out
import { chromium } from "playwright";
import { readFileSync } from "node:fs";

/** A job of _job.velt or a value of `_gpu_shown.velt`, with its buffers declared. */
function moduleOf(code) {
  const text = code.text ?? code.items.map((item) => item.text).join("\n");
  const buffers = code.params
    .map((p) =>
      Array.isArray(p)
        ? { symbol: p[1], kind: p[2], written: p[3] === "w", stored: p[4] }
        : { ...p, stored: p.type.stored },
    )
    .filter((p) => p.kind === "buffer")
    .map((p, k) => {
      const mode = p.written ? "read_write" : "read";
      return `@group(0) @binding(${k}) var<storage, ${mode}> ${p.symbol}: array<${p.stored}>;`;
    });
  return [text, ...buffers].join("\n");
}

const args = ["--enable-unsafe-webgpu", "--use-webgpu-adapter=swiftshader"];
const browser = await chromium.launch({ args });
const page = await browser.newPage();
// WebGPU is there for secure origins only.
await page.route("https://gpu.test/", (r) => r.fulfill({ body: "", contentType: "text/html" }));
await page.goto("https://gpu.test/");
await page.evaluate(async () => {
  const adapter = await navigator.gpu.requestAdapter();
  globalThis.device = await adapter.requestDevice();
});

let [texts, refused] = [0, 0];
for (const file of process.argv.slice(2)) {
  const lines = readFileSync(file, "utf8").split("\n");
  for (const line of lines.filter((l) => l.startsWith('{"t'))) {
    const code = JSON.parse(line);
    const wgsl = moduleOf(code);
    const errors = await page.evaluate(async (text) => {
      const info = await globalThis.device.createShaderModule({ code: text }).getCompilationInfo();
      return info.messages.filter((m) => m.type === "error").map((m) => [m.lineNum, m.message]);
    }, wgsl);
    texts++;
    if (errors.length > 0) {
      const [at, message] = errors[0];
      refused++;
      console.log(`${file}: ${code.name ?? code.title}: ${message}\n    ${wgsl.split("\n")[at - 1]}`);
    }
  }
}
console.log(`texts ${texts}, refused ${refused}`);
await browser.close();
process.exit(refused > 0 ? 1 : 0);
