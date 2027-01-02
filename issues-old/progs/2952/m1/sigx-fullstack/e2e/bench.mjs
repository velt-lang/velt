// A rough load test: `node e2e/bench.mjs <url> [seconds] [connections]` sends requests on keep-alive
// connections for the given time and prints requests per second and latency percentiles. A POST
// to /_sigx/fn/ sends `{"args":[]}` (a server-function call). The load generator is Node itself, so
// on a small machine it competes with the server for the cores: compare runs on one machine only.
import { Agent, request } from 'node:http';

const [url, seconds = '5', connections = '32'] = process.argv.slice(2);
const target = new URL(url);
const isFn = target.pathname.startsWith('/_sigx/fn/');
const body = isFn ? '{"args":[]}' : undefined;
const agent = new Agent({ keepAlive: true, maxSockets: Number(connections) });
const latencies = [];
let errors = 0;
const end = performance.now() + Number(seconds) * 1000;

function once() {
    return new Promise((resolve) => {
        const t0 = performance.now();
        const req = request(target, {
            agent,
            method: isFn ? 'POST' : 'GET',
            headers: isFn ? { 'content-type': 'application/json', origin: target.origin } : {},
        }, (res) => {
            res.on('data', () => {});
            res.on('end', () => {
                if (res.statusCode !== 200) errors++;
                latencies.push(performance.now() - t0);
                resolve();
            });
        });
        req.on('error', () => { errors++; resolve(); });
        req.end(body);
    });
}

async function worker() {
    while (performance.now() < end) await once();
}

const t0 = performance.now();
await Promise.all(Array.from({ length: Number(connections) }, worker));
const elapsed = (performance.now() - t0) / 1000;
latencies.sort((a, b) => a - b);
const pct = (p) => latencies[Math.min(latencies.length - 1, Math.floor(latencies.length * p))].toFixed(2);
console.log(JSON.stringify({
    url, requests: latencies.length, errors, rps: Math.round(latencies.length / elapsed),
    p50ms: Number(pct(0.5)), p99ms: Number(pct(0.99)),
}));
agent.destroy();
