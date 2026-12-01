class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function later() { await sleep(2); throw new Boom("x"); }
async function one(p) { return await p; }
let caught = 0;
async function catches(p) { try { await p; } catch (e) { caught += 1; } }
async function task(i) { const p = one(later()); void catches(p); return await never(); }
async function main() {
  for (let i = 0; i < 10; i++) { void task(i); }
  for (let k = 0; k < 200 && caught < 10; k++) await sleep(1);
  console.log("caught", caught);
}
await main();
