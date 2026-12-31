// Many requests at once with data of their own: each answer must be the one that request gets
// alone. usage: node many.mjs <url> [requests] [at once]
import assert from "node:assert/strict";
import http from "node:http";
const url = process.argv[2], total = Number(process.argv[3] ?? 40000), atOnce = Number(process.argv[4] ?? 200);
const agent = new http.Agent({ keepAlive: true, maxSockets: atOnce });
const get = (path) => new Promise((ok, no) => {
  http.get(url + path, { agent }, (r) => { let s = ""; r.setEncoding("utf8"); r.on("data", (d) => (s += d)); r.on("end", () => ok(s)); }).on("error", no);
});
const paths = Array.from({ length: 400 }, (_, i) => `/test/${i % 5 === 0 ? "late" : "list"}/${i}`);
const alone = new Map();
for (const path of paths) alone.set(path, await get(path));
assert.equal(new Set(alone.values()).size, paths.length, "every path has a page of its own");
let next = 0, wrong = 0;
const t = performance.now();
await Promise.all(Array.from({ length: atOnce }, async () => {
  while (next < total) {
    const path = paths[(next++ * 7919) % paths.length];
    if ((await get(path)) !== alone.get(path)) wrong++;
  }
}));
console.log(`${total} requests, ${atOnce} at once, ${paths.length} different pages: ${wrong} wrong (${Math.round(total / (performance.now() - t) * 1000)}/s, the client's limit)`);
assert.equal(wrong, 0);
agent.destroy();
