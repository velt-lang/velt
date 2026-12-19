// Node 22: a cluster of WORKERS processes on PORT (default 3000), each rendering every request with
// sigx's renderToString (dist/render.mjs, from node/build.mjs).
// Usage: WORKERS=4 PORT=3000 node node/server.mjs
import cluster from "node:cluster";
import http from "node:http";

const workers = parseInt(process.env.WORKERS ?? "1", 10);
const port = parseInt(process.env.PORT ?? "3000", 10);

if (cluster.isPrimary && workers > 1) {
  for (let i = 0; i < workers; i++) cluster.fork();
  cluster.on("exit", (w, code) => console.error(`worker ${w.process.pid} exited ${code}`));
  console.log(`node cluster: ${workers} workers on ${port}`);
} else {
  const { createRenderer } = await import("../dist/render.mjs");
  const render = createRenderer();
  http
    .createServer(async (req, res) => {
      const html = await render(req.url);
      if (html === null) {
        res.writeHead(404, { "content-type": "text/plain" });
        res.end("not found");
        return;
      }
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end(html);
    })
    .listen(port, "127.0.0.1", () => {
      if (workers === 1) console.log(`node: 1 process on ${port}`);
    });
}
