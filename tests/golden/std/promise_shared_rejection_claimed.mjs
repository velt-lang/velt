class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejects() { await sleep(1); throw new Boom("x"); }
async function claimer(q) { await Promise.resolve(0); await Promise.resolve(0); try { await q; } catch (e) { console.log("claimed in another task"); } }
async function main() {
  const p2 = rejects(); const c = p2;
  const s = await Promise.allSettled([p2, c]);
  console.log("settled", s.length);
  const p3 = rejects(); const q3 = p3;
  await q3.catch((e) => { console.log("catch handler"); return 0; });
  const p4 = rejects(); const q4 = p4;
  await claimer(q4);
  console.log("end");
}
await main();
