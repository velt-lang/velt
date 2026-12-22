// Bun: one process with Bun.serve({ reusePort: true }); run.sh starts N of them on one port.
// Usage: PORT=3000 bun node/bun-server.mjs
import { createRenderer } from "../dist/render.mjs";

const port = parseInt(process.env.PORT ?? "3000", 10);
const render = createRenderer();
Bun.serve({
  port,
  hostname: "127.0.0.1",
  reusePort: true,
  async fetch(req) {
    const html = await render(new URL(req.url).pathname);
    if (html === null) return new Response("not found", { status: 404 });
    return new Response(html, { headers: { "content-type": "text/html; charset=utf-8" } });
  },
});
