class Boom extends Error {}
async function rejectsSoon() { await Promise.resolve(0); throw new Boom("soon"); }
async function work() { await Promise.resolve(0); await Promise.resolve(0); }
async function first() { await Promise.resolve(0); return 1; }
async function link(prev) { return (await prev) + 1; }
let caught = 0;
async function claim(q, g) { await g; try { await q; } catch (e) { caught += 1; } }
async function main() {
  for (let r = 0; r < 200; r++) {
    const p = rejectsSoon();
    let g = first();
    for (let d = 0; d < 3; d++) {
      for (let i = 0; i < 30; i++) { void work(); }
      g = link(g);
    }
    await claim(p, g);
  }
  console.log("done", caught);
}
await main();
