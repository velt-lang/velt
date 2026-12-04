const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function later() { await sleep(1); return await never(); }
async function one(p) { return await p; }
let x = 0;
async function busyOne(p, i) { let s = 0; for (let j = 0; j < i * 20000; j++) s += j; x += s > 0 ? 1 : 0; return await p; }
async function a(i) { const p = one(later()); void busyOne(p, i); return await never(); }
async function main() { for (let i = 0; i < 100; i++) void a(i); await sleep(300); console.log("done"); }
await main();
