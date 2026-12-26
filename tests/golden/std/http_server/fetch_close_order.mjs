// Node's twin of fetch_close_order.velt: `node fetch_close_order.mjs` prints fetch_close_order.out.
import net from "node:net";

const HEAD = "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: 10\r\n\r\n";
const waiting = [];
const seen = [];
const closed = () => new Promise((ok) => (seen.length > 0 ? ok(seen.shift()) : waiting.push(ok)));
let go;
const started = new Promise((ok) => (go = ok));

const server = net.createServer((conn) => {
  conn.on("error", () => {});
  conn.once("data", async (data) => {
    const path = data.toString().split(" ")[1];
    conn.on("close", () => {
      if (path != "/cut") {
        waiting.length > 0 ? waiting.shift()(path) : seen.push(path);
      }
    });
    conn.write(`${HEAD}hello`);
    if (path == "/cut") {
      conn.end();
    } else if (path == "/late") {
      await started;
      conn.write("world");
    }
  });
});
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
const base = `http://127.0.0.1:${server.address().port}`;
const text = (chunk) => new TextDecoder().decode(chunk);

const half = await fetch(`${base}/half`);
const reader = half.body.getReader();
console.log("half:", text((await reader.read()).value));
await reader.cancel();
console.log("closed:", await closed(), half.bodyUsed);

const loop = await fetch(`${base}/loop`);
for await (const chunk of loop.body) {
  console.log("loop:", text(chunk));
  break;
}
console.log("closed:", await closed());

const late = await fetch(`${base}/late`);
const other = late.clone();
const mine = late.body.getReader();
console.log("late:", text((await mine.read()).value));
const given = mine.cancel();
go();
console.log("other:", await other.text());
await given;
console.log("closed:", await closed());

const inner = await fetch(`${base}/passed`);
const outer = new Response(inner.body);
const passed = outer.body.getReader();
console.log("passed:", text((await passed.read()).value));
await passed.cancel();
console.log("closed:", await closed());

const cut = await fetch(`${base}/cut`);
try {
  console.log(await cut.text());
} catch {
  console.log("cut: failed", cut.bodyUsed);
}
process.exit(0);
