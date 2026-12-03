class Boom extends Error {}
async function rejectsSoon() { await Promise.resolve(0); throw new Boom("soon"); }
async function work() { await Promise.resolve(0); await Promise.resolve(0); }
let caught = 0;
async function claim(q) { try { await q; } catch (e) { caught += 1; } }
async function main() {
  for (let r = 0; r < 20; r++) {
    const p = rejectsSoon();
    for (let i = 0; i < 200; i++) { void work(); }
    const c = claim(p);
    await c;
  }
  console.log("done", caught);
}
await main();
