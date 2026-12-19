// The same app served by Node, for comparison with the Velt server: the handler in
// src/server/app.ts built for Node by Vite (`pnpm build:node`), behind node:http.
// Usage: node node/server.mjs [port]   (after `pnpm build:client && pnpm build:node`)
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHandler } from '../dist/node/app.js';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist', 'client');
const template = await readFile(join(root, 'index.html'), 'utf8');
const handle = createHandler(template);
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png' };

async function asset(path) {
    if (!path.startsWith('/assets/')) return null;
    const file = normalize(join(root, path));
    if (!file.startsWith(join(root, 'assets'))) return null;
    try {
        const body = await readFile(file);
        const type = TYPES[extname(file)] ?? 'application/octet-stream';
        return new Response(body, { headers: { 'content-type': type, 'cache-control': 'public, max-age=31536000, immutable' } });
    } catch {
        return null;
    }
}

const port = Number(process.argv[2] ?? process.env.PORT ?? 3001);
createServer(async (req, res) => {
    const url = `http://${req.headers.host ?? 'localhost'}${req.url}`;
    const chunks = [];
    for await (const c of req) chunks.push(c);
    const body = chunks.length > 0 && req.method !== 'GET' && req.method !== 'HEAD' ? Buffer.concat(chunks) : undefined;
    const request = new Request(url, { method: req.method, headers: req.headers, body });
    const response = (await asset(new URL(url).pathname)) ?? (await handle(request));
    res.writeHead(response.status, Object.fromEntries(response.headers));
    if (response.body) {
        for await (const chunk of response.body) res.write(chunk);
    }
    res.end();
}).listen(port, '127.0.0.1', () => console.log(`listening on http://127.0.0.1:${port}`));
