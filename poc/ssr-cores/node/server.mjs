// The twin of http/server.velt on node:http: server.mjs <port> <processes> (1: no cluster).
import http from "node:http";
import cluster from "node:cluster";
import { makeData, page } from "./pages.mjs";

const [port, processes] = [Number(process.argv[2]), Number(process.argv[3])];
if (processes > 1 && cluster.isPrimary) {
  for (let i = 0; i < processes; i++) cluster.fork();
} else {
  const d = makeData();
  http
    .createServer((req, res) => {
      if (req.url == "/plain") {
        res.end("Hello, World!");
        return;
      }
      const html = page(req.url.slice(1), d, 1);
      res.writeHead(200, { "content-type": "text/html; charset=utf-8", "content-length": Buffer.byteLength(html) });
      res.end(html);
    })
    .listen(port, "127.0.0.1");
}
