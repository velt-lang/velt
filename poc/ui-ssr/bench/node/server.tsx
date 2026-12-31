// The list page from Node: sigx rendering, WORKERS processes (node:cluster), the data's JSON
// written as the POC writes it. /static is a finished page: what Node's http can do at most.
import cluster from "node:cluster";
import http from "node:http";
import { render, books } from "./list";

const workers = Number(process.env.WORKERS ?? "1");
if (cluster.isPrimary && workers > 1) {
  cluster.schedulingPolicy = cluster.SCHED_RR;
  for (let i = 0; i < workers; i++) cluster.fork();
  process.on("SIGTERM", () => { for (const w of Object.values(cluster.workers!)) w!.kill(); process.exit(); });
} else {
  const page = async () =>
    `<!doctype html><html><head><title>Books</title></head><body><div id="app">${await render()}</div></body></html><script>__ui={data:{}}</script><script>Object.assign(__ui.data,{"books":${JSON.stringify(books).replaceAll("<", "\\u003c")}});</script>`;
  const ready = await page();
  http.createServer(async (req, res) => {
    const body = req.url === "/static" ? ready : await page();
    res.writeHead(200, { "content-type": "text/html; charset=utf-8", "content-length": Buffer.byteLength(body) });
    res.end(body);
  }).listen(Number(process.env.PORT ?? "3000"), "127.0.0.1");
}
