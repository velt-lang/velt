// The twin of stream/server.velt on node:http: stream.mjs <port>.
import http from "node:http";
import { makeData, page } from "./pages.mjs";

const d = makeData();
let open = 0;
http
  .createServer((req, res) => {
    if (req.url == "/open") {
      res.end(`${open}`);
      return;
    }
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.write("<!DOCTYPE html><html><head><title>Late</title></head><body><p>Loading</p>");
    open++;
    setTimeout(() => {
      open--;
      res.write(page("small", d, 1));
      res.end("</body></html>");
    }, Number(req.url.slice(6)));
  })
  .listen(Number(process.argv[2]), "127.0.0.1", 4096, () => console.log("ready"));
