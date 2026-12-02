class Boom extends Error {}
let errs = [];
let held = [];
const N = 20000000;
async function rejectsSoon() { await Promise.resolve(0); const e = new Boom("x"); errs.push(e); throw e; }
async function park() { held.push(rejectsSoon()); }
function churn(e) { const keep = []; for (let i = 0; i < N; i++) { keep.push(e); keep.pop(); } }
async function claimer(q) { try { await q; } catch (e) { if (e instanceof Boom) { churn(e); } } return 0; }
async function main() {
  await (park());
  const q = held.pop();
  if (q === undefined) { return; }
  const h = (claimer(q));
  churn(errs[0]);
  await h;
  console.log("done");
}
await main();
